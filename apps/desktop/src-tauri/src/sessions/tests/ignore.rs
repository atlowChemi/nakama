//! Ignored sessions never leave the bridge (PRD 03 FR-18, AC-9), the list applies live, and
//! summaries carry the launching app (FR-17, AC-10).

use nakama_core::ignore::{Ignore, IgnoreList, Matcher};
use nakama_core::launcher::{Launcher, LauncherKind};
use nakama_core::reducer::Launch;
use nakama_core::store::Intake;

use super::*;

/// A session started in `folder`, as the store keeps it.
fn session_in(index: usize, folder: &Path) -> SessionEvent {
    SessionEvent {
        id: format!("start-{index}"),
        session: key(index),
        ..start_event(Some(folder), folder)
    }
}

fn ignoring(folders: &[&Path]) -> Arc<Ignore> {
    let ignore = Arc::new(Ignore::in_memory(None));
    ignore.set(&list(folders)).unwrap();
    ignore
}

fn list(folders: &[&Path]) -> IgnoreList {
    IgnoreList {
        folders: folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect(),
        launchers: Vec::new(),
    }
}

fn keys(summaries: &[SessionSummary]) -> Vec<SessionKey> {
    summaries
        .iter()
        .map(|summary| summary.key.clone())
        .collect()
}

/// Collects change events until the sessions hidden and the sessions sent so far satisfy `done`.
/// Resolver resends may land in between, so no one event is expected to hold everything.
fn collect_until(
    received: &std_mpsc::Receiver<SessionsChanged>,
    done: impl Fn(&HashSet<SessionKey>, &HashSet<SessionKey>) -> bool,
) -> (HashSet<SessionKey>, HashSet<SessionKey>) {
    let (mut hidden, mut sent) = (HashSet::new(), HashSet::new());
    while !done(&hidden, &sent) {
        let changed = received.recv_timeout(RESOLVE_WAIT).expect("a change event");
        hidden.extend(changed.hidden);
        sent.extend(changed.sessions.into_iter().map(|summary| summary.key));
    }
    (hidden, sent)
}

/// Waits for the first change event that `found` accepts, skipping the others (the resolver's
/// own resends).
fn next_matching(
    received: &std_mpsc::Receiver<SessionsChanged>,
    found: impl Fn(&SessionsChanged) -> bool,
) -> SessionsChanged {
    loop {
        let changed = received.recv_timeout(RESOLVE_WAIT).expect("a change event");
        if found(&changed) {
            return changed;
        }
    }
}

#[test]
fn ignored_sessions_are_not_listed_got_or_sent() {
    let dir = TempDir::new().unwrap();
    let shown = dir.path().join("work/app");
    let agents = dir.path().join("Agent App/agent");
    let hidden = agents.join("task-1");
    let events = [session_in(0, &shown), session_in(1, &hidden)];
    // Stored before the folder was ignored: still never shown.
    let path = stored(dir.path(), &events);
    let reader =
        SessionReader::open(&path, Arc::new(Worktrees::start())).with_ignore(ignoring(&[&agents]));

    let listed = async_runtime::block_on(reader.list()).unwrap();
    assert_eq!(keys(&listed), [key(0)]);
    assert!(
        async_runtime::block_on(reader.get(key(1)))
            .unwrap()
            .is_none()
    );
    assert!(
        async_runtime::block_on(reader.get(key(0)))
            .unwrap()
            .is_some()
    );

    let (emitted, received) = std_mpsc::channel();
    let (mut on_change, _on_removed) = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );
    on_change(
        events
            .iter()
            .map(|event| nakama_core::reducer::reduce(None, event))
            .collect(),
    );
    let changed = received.recv_timeout(RESOLVE_WAIT).expect("sent at once");
    assert_eq!(keys(&changed.sessions), [key(0)]);
    assert_eq!(changed.hidden, [key(1)]);
}

#[test]
fn a_session_hidden_by_its_repository_is_dropped_once_resolved() {
    gated_resolver!(resolve, GATE);
    let dir = TempDir::new().unwrap();
    let (main, folder, _) = linked_worktree(dir.path(), "feature");
    let event = start_event(Some(&folder), &folder);
    let path = stored(dir.path(), std::slice::from_ref(&event));
    // The repository's main worktree is ignored; the session runs in a linked worktree elsewhere.
    let worktrees = Arc::new(Worktrees::start_with(resolve, Duration::from_secs(60)));
    let reader = SessionReader::open(&path, worktrees).with_ignore(ignoring(&[&main]));
    let (emitted, received) = std_mpsc::channel();
    let (mut on_change, _on_removed) = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );

    on_change(vec![nakama_core::reducer::reduce(None, &event)]);
    let first = received.recv_timeout(RESOLVE_WAIT).expect("sent at once");
    assert_eq!(
        keys(&first.sessions),
        [key(0)],
        "its folder alone is not ignored"
    );
    *GATE.lock().unwrap() = true;
    let resolved = next_matching(&received, |changed| !changed.hidden.is_empty());
    assert_eq!(resolved.hidden, [key(0)]);
    assert!(resolved.sessions.is_empty());
    assert!(async_runtime::block_on(reader.list()).unwrap().is_empty());
}

#[test]
fn a_changed_list_sends_every_session_again() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("one");
    let second = dir.path().join("two");
    let path = stored(dir.path(), &[session_in(0, &first), session_in(1, &second)]);
    let ignore = Arc::new(Ignore::in_memory(None));
    let reader =
        SessionReader::open(&path, Arc::new(Worktrees::start())).with_ignore(Arc::clone(&ignore));
    let (emitted, received) = std_mpsc::channel();
    let _callbacks = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );
    assert_eq!(async_runtime::block_on(reader.list()).unwrap().len(), 2);

    ignore.set(&list(&[&first])).unwrap();
    async_runtime::block_on(reader.refilter()).unwrap();
    let (hidden, _) = collect_until(&received, |hidden, sent| {
        hidden.contains(&key(0)) && sent.contains(&key(1))
    });
    assert!(!hidden.contains(&key(1)));
    assert_eq!(
        keys(&async_runtime::block_on(reader.list()).unwrap()),
        [key(1)]
    );

    ignore.set(&IgnoreList::default()).unwrap();
    async_runtime::block_on(reader.refilter()).unwrap();
    collect_until(&received, |_, sent| sent.contains(&key(0)));
    assert_eq!(async_runtime::block_on(reader.list()).unwrap().len(), 2);
}

/// An intake whose every process was launched from one app, and which ignores that app.
#[derive(Debug)]
struct LaunchedFrom(&'static str, Option<&'static str>);

impl Intake for LaunchedFrom {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn launcher(&mut self, _pid: u32, _seen_at: Timestamp) -> Option<Launcher> {
        Some(Launcher {
            kind: LauncherKind::Terminal,
            name: self.0.to_owned(),
        })
    }

    fn ignores_launcher(&self, launcher: &Launcher) -> bool {
        Some(launcher.name.as_str()) == self.1
    }
}

#[test]
fn summaries_carry_the_launching_app() {
    let mut store = Store::open_in_memory().unwrap();
    let event = SessionEvent {
        pid: Some(4242),
        ..start_event(None, Path::new("/work"))
    };
    let changed = store
        .append_all_with(
            std::slice::from_ref(&event),
            &mut LaunchedFrom("iTerm", None),
        )
        .unwrap();
    assert_eq!(
        SessionSummary::from(&changed[0]).launcher,
        Some(LaunchingApp {
            kind: LaunchingAppKind::Terminal,
            name: "iTerm".to_owned(),
        })
    );
    let json = serde_json::to_value(SessionSummary::from(&changed[0])).unwrap();
    assert_eq!(json["launcher"]["kind"], "terminal");

    // Without a known launcher, the field is `null`.
    assert_eq!(
        SessionSummary::from(&started_in(None, Path::new("/work"))).launcher,
        None
    );
}

#[test]
fn a_launcher_on_the_list_is_never_stored() {
    let mut store = Store::open_in_memory().unwrap();
    let event = SessionEvent {
        pid: Some(4242),
        ..start_event(None, Path::new("/work"))
    };
    let changed = store
        .append_all_with(
            std::slice::from_ref(&event),
            &mut LaunchedFrom("Agent App", Some("Agent App")),
        )
        .unwrap();
    assert!(changed.is_empty());
    assert!(store.sessions().unwrap().is_empty());
}

#[test]
fn a_stored_session_is_hidden_by_its_launcher() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nakama.db");
    let mut store = Store::open(&path).unwrap();
    let event = SessionEvent {
        pid: Some(4242),
        ..start_event(None, Path::new("/work"))
    };
    // Stored before the launcher was ignored.
    store
        .append_all_with(
            std::slice::from_ref(&event),
            &mut LaunchedFrom("Agent App", None),
        )
        .unwrap();
    drop(store);
    let ignore = Arc::new(Ignore::in_memory(None));
    let reader =
        SessionReader::open(&path, Arc::new(Worktrees::start())).with_ignore(Arc::clone(&ignore));
    assert_eq!(async_runtime::block_on(reader.list()).unwrap().len(), 1);
    ignore
        .set(&IgnoreList {
            folders: Vec::new(),
            launchers: vec!["agent app".to_owned()],
        })
        .unwrap();
    assert!(async_runtime::block_on(reader.list()).unwrap().is_empty());
    assert!(
        async_runtime::block_on(reader.get(key(0)))
            .unwrap()
            .is_none()
    );
}

/// A matcher for these folders and launchers, resolving no symlinks and keeping case.
fn exact(folders: &[&str], launchers: &[&str]) -> Matcher {
    let list = IgnoreList {
        folders: folders.iter().map(|&folder| folder.to_owned()).collect(),
        launchers: launchers.iter().map(|&name| name.to_owned()).collect(),
    };
    Matcher::with(&list, None, false, |_| None).unwrap()
}

#[test]
fn each_folder_and_the_launcher_can_hide_a_session_alone() {
    // Started in /cwd with project folder /project, on the card of /key, written /path.
    let mut state = started_in(Some(Path::new("/project")), Path::new("/cwd"));
    state.set_launch(Some(Launch {
        pid: 4242,
        launcher: Some(Launcher {
            kind: LauncherKind::Other,
            name: "Agent App".to_owned(),
        }),
        started: None,
    }));
    let mut summary = SessionSummary::from(&state);
    summary.project = Some(ProjectLocation {
        key: "/key".to_owned(),
        path: "/path".to_owned(),
        worktree: None,
    });
    for (by, matcher) in [
        ("project folder", exact(&["/project"], &[])),
        ("start folder", exact(&["/cwd"], &[])),
        ("repository key", exact(&["/key"], &[])),
        ("repository path", exact(&["/path"], &[])),
        ("launcher", exact(&[], &["Agent App"])),
    ] {
        assert!(hidden(&state, &summary, &matcher), "hidden by its {by}");
    }
    assert!(!hidden(
        &state,
        &summary,
        &exact(&["/other"], &["Terminal"])
    ));
    assert!(!hidden(&state, &summary, &Matcher::default()));
}
