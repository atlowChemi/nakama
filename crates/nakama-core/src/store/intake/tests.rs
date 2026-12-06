//! The store's intake: launching apps kept with sessions, and ignored sessions never stored
//! (PRD 03 FR-17, FR-18, AC-9).

use std::collections::HashMap;
use std::path::Path;

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey, SessionStarted, Source,
    Timestamp, TurnStarted,
};

use super::Intake;
use crate::ignore::{IgnoreList, Matcher};
use crate::launcher::{Launcher, LauncherKind};
use crate::reducer::Status;
use crate::store::Store;

/// An intake with a fixed process table and ignore list, which counts what it was asked.
#[derive(Debug, Default)]
struct Fake {
    launchers: HashMap<u32, Launcher>,
    asked: Vec<u32>,
    ignore: Matcher,
    /// When the process holding each PID now started, in microseconds.
    started: HashMap<u32, u64>,
}

impl Fake {
    fn with_launcher(mut self, pid: u32, name: &str) -> Self {
        self.launchers.insert(pid, app(name));
        self
    }

    /// PID `pid` is now held by a process that started at `micros`.
    fn with_start(mut self, pid: u32, micros: u64) -> Self {
        self.started.insert(pid, micros);
        self
    }

    fn ignoring(mut self, folders: &[&str], launchers: &[&str]) -> Self {
        self.ignore = matcher(folders, launchers);
        self
    }
}

impl Intake for Fake {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn launcher(&mut self, pid: u32, _seen_at: Timestamp) -> Option<Launcher> {
        self.asked.push(pid);
        self.launchers.get(&pid).cloned()
    }

    fn process_started(&mut self, pid: u32, seen_at: Timestamp) -> Option<Timestamp> {
        let started = Timestamp::from_micros(*self.started.get(&pid)?);
        (started <= seen_at).then_some(started)
    }

    fn ignores_folders(&self, folders: &[&str]) -> bool {
        self.ignore.hides(folders.iter().copied(), None)
    }

    fn ignores_launcher(&self, launcher: &Launcher) -> bool {
        self.ignore.hides_launcher(launcher)
    }
}

fn matcher(folders: &[&str], launchers: &[&str]) -> Matcher {
    let list = IgnoreList {
        folders: folders.iter().map(|&entry| entry.to_owned()).collect(),
        launchers: launchers.iter().map(|&entry| entry.to_owned()).collect(),
    };
    Matcher::with(&list, Some(Path::new("/Users/me")), false, |_| None).unwrap()
}

fn app(name: &str) -> Launcher {
    Launcher {
        kind: LauncherKind::Other,
        name: name.to_owned(),
    }
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn event(id: &str, session: &str, micros: u64, pid: Option<u32>, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: key(session),
        tool: ReportingTool::ClaudeCode,
        pid,
        cwd: Some("/work/project".to_owned()),
        project_dir: Some("/work/project".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn prompt(id: &str, session: &str, micros: u64, pid: Option<u32>) -> SessionEvent {
    event(
        id,
        session,
        micros,
        pid,
        EventBody::TurnStarted(TurnStarted::default()),
    )
}

fn start(id: &str, session: &str, micros: u64, pid: u32) -> SessionEvent {
    event(
        id,
        session,
        micros,
        Some(pid),
        EventBody::SessionStarted(SessionStarted::default()),
    )
}

fn in_folder(mut event: SessionEvent, project_dir: Option<&str>, cwd: &str) -> SessionEvent {
    event.project_dir = project_dir.map(str::to_owned);
    event.cwd = Some(cwd.to_owned());
    event
}

fn launcher_of(store: &Store, session: &str) -> Option<Launcher> {
    store
        .session(&key(session))
        .unwrap()
        .and_then(|state| state.launcher().cloned())
}

fn stored_events(store: &Store) -> i64 {
    store
        .conn
        .query_row("SELECT count(*) FROM events", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn the_launcher_is_resolved_once_per_process() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default().with_launcher(10, "Terminal");
    let changed = store
        .append_all_with(
            &[
                start("e1", "s1", 1_000, 10),
                prompt("e2", "s1", 2_000, Some(10)),
                prompt("e3", "s1", 3_000, None),
            ],
            &mut intake,
        )
        .unwrap();
    assert_eq!(changed[0].launcher(), Some(&app("Terminal")));
    store
        .append_all_with(&[prompt("e4", "s1", 4_000, Some(10))], &mut intake)
        .unwrap();
    assert_eq!(intake.asked, [10]);
    assert_eq!(launcher_of(&store, "s1"), Some(app("Terminal")));
}

/// A session revived by another process's event, after an end whose resume was missed, moves
/// its launch to that process, as a `session.started` would. Events that do not revive it (the
/// dead process's, or another's older than the end) leave the launch as it was.
/// A resume whose `session.started` was missed, on a process that got the dead process's PID
/// back: the process's start time tells it apart, so its event revives the session and moves the
/// launch to it. The dead process's own late event, seen before the new process started, does not.
#[test]
fn a_new_process_on_the_dead_processs_pid_revives_the_session() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default()
        .with_launcher(10, "Claude")
        .with_start(10, 500);
    let exited = event(
        "e2",
        "s1",
        2_000,
        Some(10),
        EventBody::SessionEnded(nakama_schema::SessionEnded {
            reason: Some(crate::liveness::PROCESS_EXITED_REASON.to_owned()),
        }),
    );
    store
        .append_all_with(&[start("e1", "s1", 1_000, 10), exited], &mut intake)
        .unwrap();
    let state = |store: &Store| store.session(&key("s1")).unwrap().unwrap();
    assert_eq!(
        state(&store).launch().and_then(|launch| launch.started),
        Some(Timestamp::from_micros(500))
    );

    let mut intake = intake.with_start(10, 3_000);
    store
        .append_all_with(&[prompt("e3", "s1", 2_500, Some(10))], &mut intake)
        .unwrap();
    assert_eq!(state(&store).status(), Status::Ended);

    store
        .append_all_with(&[prompt("e4", "s1", 4_000, Some(10))], &mut intake)
        .unwrap();
    let revived = state(&store);
    assert_eq!(revived.status(), Status::Working);
    assert_eq!(
        revived.launch().and_then(|launch| launch.started),
        Some(Timestamp::from_micros(3_000))
    );

    // A rebuild from the events keeps the launch, and with it the revival.
    store.rebuild().unwrap();
    assert_eq!(state(&store).status(), Status::Working);
}

#[test]
fn a_process_that_revives_the_session_is_resolved_as_its_launch() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default()
        .with_launcher(10, "Claude")
        .with_launcher(20, "Claude")
        .with_launcher(30, "Claude");
    let exited = event(
        "e2",
        "s1",
        2_000,
        Some(10),
        EventBody::SessionEnded(nakama_schema::SessionEnded {
            reason: Some(crate::liveness::PROCESS_EXITED_REASON.to_owned()),
        }),
    );
    store
        .append_all_with(&[start("e1", "s1", 1_000, 10), exited], &mut intake)
        .unwrap();
    store
        .append_all_with(
            &[
                prompt("e3", "s1", 3_000, Some(10)),
                prompt("e4", "s1", 1_500, Some(30)),
            ],
            &mut intake,
        )
        .unwrap();
    let launch_pid = |store: &Store| {
        store
            .session(&key("s1"))
            .unwrap()
            .and_then(|state| state.launch().map(|launch| launch.pid))
    };
    assert_eq!(launch_pid(&store), Some(10));
    assert_eq!(intake.asked, [10]);

    store
        .append_all_with(&[prompt("e5", "s1", 4_000, Some(20))], &mut intake)
        .unwrap();
    assert_eq!(launch_pid(&store), Some(20));
    assert_eq!(intake.asked, [10, 20]);
}

#[test]
fn an_unknown_launcher_is_not_asked_again() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default();
    for (id, micros) in [("e1", 1_000), ("e2", 2_000)] {
        store
            .append_all_with(&[prompt(id, "s1", micros, Some(10))], &mut intake)
            .unwrap();
    }
    assert_eq!(intake.asked, [10]);
    assert_eq!(launcher_of(&store, "s1"), None);
}

#[test]
fn a_resume_in_another_process_is_resolved_again() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default()
        .with_launcher(10, "Terminal")
        .with_launcher(20, "VS Code");
    store
        .append_all_with(&[start("e1", "s1", 1_000, 10)], &mut intake)
        .unwrap();
    // A stray event of another process is not a resume.
    store
        .append_all_with(&[prompt("e2", "s1", 2_000, Some(20))], &mut intake)
        .unwrap();
    assert_eq!(launcher_of(&store, "s1"), Some(app("Terminal")));
    store
        .append_all_with(&[start("e3", "s1", 3_000, 20)], &mut intake)
        .unwrap();
    assert_eq!(launcher_of(&store, "s1"), Some(app("VS Code")));
    assert_eq!(intake.asked, [10, 20]);
}

#[test]
fn appending_without_an_intake_keeps_the_launcher() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .append_all_with(
            &[start("e1", "s1", 1_000, 10)],
            &mut Fake::default().with_launcher(10, "Terminal"),
        )
        .unwrap();
    store.append(&start("e2", "s1", 2_000, 20)).unwrap();
    assert_eq!(launcher_of(&store, "s1"), Some(app("Terminal")));
}

#[test]
fn replay_and_rebuild_keep_the_launcher() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .append_all_with(
            &[
                start("e1", "s1", 1_000, 10),
                start("e2", "s2", 1_500, 20),
                prompt("e3", "s1", 2_000, Some(10)),
            ],
            &mut Fake::default().with_launcher(10, "Terminal"),
        )
        .unwrap();
    let stored = store.sessions().unwrap();
    assert_eq!(store.replay().unwrap(), stored);
    store.rebuild().unwrap();
    assert_eq!(store.sessions().unwrap(), stored);
    assert_eq!(launcher_of(&store, "s1"), Some(app("Terminal")));
    let s2 = store.session(&key("s2")).unwrap().unwrap();
    assert_eq!(s2.launch().map(|launch| launch.pid), Some(20));
    assert_eq!(s2.launcher(), None);
}

#[test]
fn an_ignored_folder_is_never_stored() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake =
        Fake::default().ignoring(&["~/Library/Application Support/Agent App/agent/"], &[]);
    let hidden = "/Users/me/Library/Application Support/Agent App/agent/task-1";
    let changed = store
        .append_all_with(
            &[
                in_folder(start("e1", "hidden", 1_000, 10), Some(hidden), hidden),
                in_folder(
                    prompt("e2", "hidden", 2_000, Some(10)),
                    Some(hidden),
                    "/tmp",
                ),
                start("e3", "shown", 3_000, 30),
            ],
            &mut intake,
        )
        .unwrap();
    let keys: Vec<_> = changed
        .iter()
        .map(|state| state.key().id.as_str())
        .collect();
    assert_eq!(keys, ["shown"]);
    assert_eq!(stored_events(&store), 1);
    assert!(store.session(&key("hidden")).unwrap().is_none());
}

#[test]
fn a_launcher_on_the_list_is_never_stored() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default()
        .with_launcher(10, "Agent App")
        .with_launcher(20, "Terminal")
        .ignoring(&[], &["agent app"]);
    store
        .append_all_with(
            &[start("e1", "s1", 1_000, 10), start("e2", "s2", 1_000, 20)],
            &mut intake,
        )
        .unwrap();
    assert!(store.session(&key("s1")).unwrap().is_none());
    assert_eq!(launcher_of(&store, "s2"), Some(app("Terminal")));
    assert_eq!(stored_events(&store), 1);
}

#[test]
fn the_working_directory_counts_only_without_a_project_folder() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default().ignoring(&["/ignored"], &[]);
    // `cd` into an ignored folder does not hide a session with a project folder.
    store
        .append_all_with(
            &[
                in_folder(start("e1", "s1", 1_000, 10), Some("/work"), "/work"),
                in_folder(
                    prompt("e2", "s1", 2_000, Some(10)),
                    Some("/work"),
                    "/ignored/x",
                ),
                // An older producer: no project folder, so where it works is all there is.
                in_folder(start("e3", "s2", 1_000, 20), None, "/ignored/y"),
            ],
            &mut intake,
        )
        .unwrap();
    assert_eq!(stored_events(&store), 2);
    assert!(store.session(&key("s2")).unwrap().is_none());
}

#[test]
fn a_stored_project_folder_hides_later_events_without_one() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .append(&in_folder(
            start("e1", "s1", 1_000, 10),
            None,
            "/later-ignored/x",
        ))
        .unwrap();
    let mut intake = Fake::default().ignoring(&["/later-ignored"], &[]);
    store
        .append_all_with(
            &[in_folder(
                prompt("e2", "s1", 2_000, Some(10)),
                None,
                "/elsewhere",
            )],
            &mut intake,
        )
        .unwrap();
    assert_eq!(stored_events(&store), 1);
}

#[test]
fn a_change_to_the_list_applies_to_the_next_event() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default();
    store
        .append_all_with(&[start("e1", "s1", 1_000, 10)], &mut intake)
        .unwrap();
    intake.ignore = matcher(&["/work"], &[]);
    let changed = store
        .append_all_with(&[prompt("e2", "s1", 2_000, Some(10))], &mut intake)
        .unwrap();
    assert!(changed.is_empty());
    intake.ignore = Matcher::default();
    store
        .append_all_with(&[prompt("e3", "s1", 3_000, Some(10))], &mut intake)
        .unwrap();
    assert_eq!(stored_events(&store), 2);
}

#[test]
fn an_ignored_folder_never_looks_up_the_launcher() {
    let mut store = Store::open_in_memory().unwrap();
    let mut intake = Fake::default()
        .with_launcher(10, "Terminal")
        .ignoring(&["/work"], &[]);
    for (id, micros) in [("e1", 1_000), ("e2", 2_000)] {
        store
            .append_all_with(&[start(id, "s1", micros, 10)], &mut intake)
            .unwrap();
    }
    assert!(intake.asked.is_empty(), "{:?}", intake.asked);
    assert_eq!(stored_events(&store), 0);
}
