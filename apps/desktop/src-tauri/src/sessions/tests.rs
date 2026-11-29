use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use nakama_core::ingest::IngestConfig;
use nakama_schema::framing::encode_batch;
use nakama_schema::{
    AttentionRequest, AttentionRequested, Batch, EventBody, EventKind, SCHEMA_VERSION,
    SessionEnded, SessionEvent, SessionStarted, Source, ToolFinished, ToolOutcome, ToolStarted,
    TurnFinished, TurnStarted,
};
use tauri::Manager;
use tauri::test::mock_app;
use tempfile::TempDir;
use tokio::time::Instant;

use super::coalesce::{self, Change, INTERVAL};
use super::*;
use crate::ingest;

/// Sessions the scripted events spread over.
const SESSIONS: usize = 7;

fn key(session: usize) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: format!("s{session}"),
    }
}

/// Event `index` of a script that cycles every session through a turn: prompt, tool call,
/// permission, tool result, turn end. Sessions end in different statuses.
fn scripted(index: usize) -> SessionEvent {
    let session = index % SESSIONS;
    let body = match (index / SESSIONS) % 5 {
        0 => EventBody::TurnStarted(TurnStarted {
            prompt_preview: Some(format!("prompt {index}")),
            ..TurnStarted::default()
        }),
        1 => EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some(format!("call-{index}")),
            tool_name: "Bash".to_owned(),
            summary: Some(format!("make test-{index}")),
        }),
        2 => EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: Some("rm -rf build".to_owned()),
                message: None,
            },
        }),
        3 => EventBody::ToolFinished(ToolFinished {
            tool_use_id: None,
            tool_name: "Bash".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: None,
        }),
        _ => EventBody::TurnFinished(TurnFinished {
            last_message_preview: Some(format!("done {index}")),
        }),
    };
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!("e{index}"),
        timestamp: Timestamp::from_micros(1_000_000 + 10 * index as u64),
        session: key(session),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        // After its first event, each session runs `cd apps/desktop`.
        cwd: Some(if index < SESSIONS {
            format!("/work/project-{}", session % 3)
        } else {
            format!("/work/project-{}/apps/desktop", session % 3)
        }),
        project_dir: Some(format!("/work/project-{}", session % 3)),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn script(count: usize) -> Vec<SessionEvent> {
    (0..count).map(scripted).collect()
}

/// Applies `events` to an in-memory store, one commit each, as the ingest server would: the
/// changes each commit hands the bridge, and the store's final summaries.
fn commit_each(events: &[SessionEvent]) -> (Vec<Vec<SessionState>>, Vec<SessionSummary>) {
    let mut store = Store::open_in_memory().unwrap();
    let changes = events
        .iter()
        .map(|event| store.append(event).unwrap().into_iter().collect())
        .collect();
    let finals = store
        .sessions()
        .unwrap()
        .iter()
        .map(SessionSummary::from)
        .collect();
    (changes, finals)
}

/// What the UI holds after loading nothing and applying every event in order.
fn apply_all<'a>(
    events: impl IntoIterator<Item = &'a SessionsChanged>,
) -> HashMap<SessionKey, SessionSummary> {
    let mut sessions = HashMap::new();
    for event in events {
        for summary in &event.sessions {
            sessions.insert(summary.key.clone(), summary.clone());
        }
    }
    sessions
}

fn by_key(summaries: Vec<SessionSummary>) -> HashMap<SessionKey, SessionSummary> {
    summaries
        .into_iter()
        .map(|summary| (summary.key.clone(), summary))
        .collect()
}

/// Feeds `changes` to the coalescer, one every `gap` of virtual time, and returns each event it
/// emitted with the virtual time it went out at. The clock is paused: it jumps to the next timer
/// whenever both sides wait, so the result never depends on the machine's load.
fn coalesce_in_virtual_time(
    changes: Vec<Vec<SessionState>>,
    gap: Duration,
) -> Vec<(Duration, SessionsChanged)> {
    coalesce_messages(changes.into_iter().map(Change::Committed).collect(), gap)
}

/// [`coalesce_in_virtual_time`] with any messages; sessions are indexed under their project
/// folder, as in the app.
fn coalesce_messages(changes: Vec<Change>, gap: Duration) -> Vec<(Duration, SessionsChanged)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(async move {
        let start = Instant::now();
        let (sender, receiver) = mpsc::unbounded_channel();
        let (emitted, events) = std_mpsc::channel();
        let task = tokio::spawn(coalesce::run(
            receiver,
            INTERVAL,
            |state: &SessionState| SessionSummary::from(state),
            |state: &SessionState| project_folder(state.facts()).map(PathBuf::from),
            move |changed| {
                emitted.send((start.elapsed(), changed)).unwrap();
            },
        ));
        for changed in changes {
            sender.send(changed).unwrap();
            if !gap.is_zero() {
                tokio::time::sleep(gap).await;
            }
        }
        drop(sender);
        task.await.unwrap();
        events.try_iter().collect()
    })
}

fn assert_spaced(emitted: &[(Duration, SessionsChanged)]) {
    for pair in emitted.windows(2) {
        let gap = pair[1].0.checked_sub(pair[0].0).unwrap();
        assert!(gap >= INTERVAL, "two events {gap:?} apart");
    }
}

#[test]
fn a_burst_of_500_events_over_a_second_makes_a_handful_of_ui_events() {
    let events = script(500);
    let (changes, finals) = commit_each(&events);

    // 500 commits, one every 2 ms of virtual time: a busy second.
    let emitted = coalesce_in_virtual_time(changes, Duration::from_millis(2));

    // The first change goes out at once, then one event per interval: 1 s / 200 ms, plus the
    // first and the trailing one.
    assert!(emitted.len() <= 7, "{} UI events", emitted.len());
    assert_eq!(emitted[0].0, Duration::ZERO);
    assert_spaced(&emitted);
    // Each event names a session once.
    for (_, changed) in &emitted {
        let keys: HashSet<_> = changed
            .sessions
            .iter()
            .map(|summary| &summary.key)
            .collect();
        assert_eq!(keys.len(), changed.sessions.len(), "{changed:?}");
    }
    // Applying the events gives exactly the store's final state.
    let shown = apply_all(emitted.iter().map(|(_, changed)| changed));
    assert_eq!(shown.len(), SESSIONS);
    assert_eq!(shown, by_key(finals));
}

#[test]
fn a_burst_of_500_events_at_once_makes_at_most_two_ui_events() {
    let events = script(500);
    let (changes, finals) = commit_each(&events);

    let emitted = coalesce_in_virtual_time(changes, Duration::ZERO);

    assert!(emitted.len() <= 2, "{} UI events", emitted.len());
    assert_spaced(&emitted);
    let shown = apply_all(emitted.iter().map(|(_, changed)| changed));
    assert_eq!(shown, by_key(finals));
}

#[test]
fn a_change_after_a_quiet_spell_goes_out_at_once_and_a_late_one_trails() {
    let events = script(3);
    let (changes, _) = commit_each(&events);

    // Three changes, 500 ms apart: each goes out the moment it arrives.
    let emitted = coalesce_in_virtual_time(changes.clone(), Duration::from_millis(500));
    let times: Vec<_> = emitted.iter().map(|(at, _)| *at).collect();
    assert_eq!(
        times,
        [0, 500, 1000].map(Duration::from_millis),
        "{emitted:?}"
    );

    // Three changes 50 ms apart: the first at once, the other two together one interval later.
    let emitted = coalesce_in_virtual_time(changes, Duration::from_millis(50));
    let times: Vec<_> = emitted.iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [Duration::ZERO, INTERVAL]);
    assert_eq!(emitted[1].1.sessions.len(), 2);
}

#[test]
fn summaries_carry_the_reducer_state() {
    let events: Vec<_> = (0..3 * SESSIONS).map(scripted).collect();
    let (_, finals) = commit_each(&events);
    let s0 = finals.iter().find(|summary| summary.key == key(0)).unwrap();

    // s0 saw: prompt, tool call, permission.
    assert_eq!(s0.status, SessionStatus::NeedsYou);
    assert_eq!(s0.cwd.as_deref(), Some("/work/project-0/apps/desktop"));
    assert_eq!(s0.project_dir.as_deref(), Some("/work/project-0"));
    assert_eq!(s0.start_cwd.as_deref(), Some("/work/project-0"));
    assert_eq!(s0.tool, Some(ReportingTool::ClaudeCode));
    assert_eq!(s0.last_prompt_preview.as_deref(), Some("prompt 0"));
    let attention = s0.attention.as_ref().unwrap();
    assert!(matches!(
        attention.request,
        AttentionRequest::Permission { .. }
    ));
    assert_eq!(attention.since, events[2 * SESSIONS].timestamp);
    assert_eq!(s0.status_since, events[2 * SESSIONS].timestamp);
    let tool = s0.running_tool.as_ref().unwrap();
    assert_eq!(tool.tool_name, "Bash");
    assert_eq!(
        tool.summary.as_deref(),
        Some(&*format!("make test-{SESSIONS}"))
    );
    assert_eq!(s0.first_event_at, events[0].timestamp);
    assert_eq!(s0.last_event_at, events[2 * SESSIONS].timestamp);
    assert_eq!(s0.last_event_kind, EventKind::AttentionRequested);
    assert_eq!(s0.error, None);
    assert_eq!(s0.end_reason, None);
}

const PARENT_HOST: &str = "local_00000000-0000-4000-8000-000000000001";
const CHILD_HOST: &str = "local_00000000-0000-4000-8000-000000000002";

/// Session `session`'s event in Desktop session `host`, titled `host_title` by Desktop.
fn in_desktop(
    index: usize,
    session: usize,
    host: &str,
    host_title: &str,
    body: EventBody,
) -> SessionEvent {
    SessionEvent {
        id: format!("desktop-{index}"),
        timestamp: Timestamp::from_micros(10_000 + index as u64),
        session: key(session),
        host_session_id: Some(host.to_owned()),
        host_title: Some(host_title.to_owned()),
        body,
        ..scripted(session)
    }
}

/// Session 1's call that started Desktop session [`CHILD_HOST`].
fn starts_child(index: usize) -> SessionEvent {
    in_desktop(
        index,
        1,
        PARENT_HOST,
        "Fix login bug",
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("start".to_owned()),
            tool_name: "mcp__ccd_session__start_session".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: Some(nakama_schema::ChildSession {
                host_session_id: CHILD_HOST.to_owned(),
                title: Some("Write the docs".to_owned()),
            }),
        }),
    )
}

fn child_started(index: usize, host_title: &str) -> SessionEvent {
    in_desktop(
        index,
        0,
        CHILD_HOST,
        host_title,
        EventBody::SessionStarted(SessionStarted::default()),
    )
}

#[test]
fn summaries_carry_the_parent_and_the_resolved_title() {
    let (_, finals) = commit_each(&[child_started(1, "Write the docs"), starts_child(2)]);
    let finals = by_key(finals);
    let child = &finals[&key(0)];
    assert_eq!(child.parent, Some(key(1)));
    assert_eq!(
        child.title.as_deref(),
        Some("Write the docs"),
        "Desktop's title"
    );
    let parent = &finals[&key(1)];
    assert_eq!(parent.parent, None);
    assert_eq!(parent.title.as_deref(), Some("Fix login bug"));

    // A custom title wins over Desktop's.
    let renamed = SessionEvent {
        id: "renamed".to_owned(),
        body: EventBody::TurnStarted(TurnStarted {
            title: Some("Docs pass".to_owned()),
            ..TurnStarted::default()
        }),
        ..child_started(3, "Write the docs")
    };
    let (_, finals) = commit_each(&[child_started(1, "Write the docs"), renamed]);
    assert_eq!(finals[0].title.as_deref(), Some("Docs pass"));

    // No title at all: Home falls back to the latest prompt.
    let (_, finals) = commit_each(&[scripted(0)]);
    assert_eq!(finals[0].title, None);
    assert_eq!(finals[0].parent, None);
}

#[test]
fn a_link_that_arrives_without_a_new_event_is_sent_and_kept() {
    // The child reports first; the parent's call then links it without a new event of its own,
    // so both of its states have the same newest event.
    let (changes, _) = commit_each(&[child_started(1, "Write the docs"), starts_child(2)]);
    let unlinked = changes[0][0].clone();
    assert_eq!(unlinked.parent(), None);
    let mut store = Store::open_in_memory().unwrap();
    store.append(&child_started(1, "Write the docs")).unwrap();
    let linked_commit = store.append_all([&starts_child(2)]).unwrap();
    let linked = linked_commit
        .iter()
        .find(|state| *state.key() == key(0))
        .cloned()
        .expect("the child is in the commit");
    assert_eq!(linked.last_event_key(), unlinked.last_event_key());

    let folder = PathBuf::from(project_folder(linked.facts()).unwrap());
    let emitted = coalesce_messages(
        vec![
            Change::Committed(vec![unlinked.clone()]),
            Change::Committed(linked_commit),
            // A command's older read must not undo the link, and a resend carries it.
            Change::Seen(vec![unlinked]),
            Change::Resolved(folder),
        ],
        Duration::from_millis(1),
    );
    let last_child = emitted
        .iter()
        .rev()
        .find_map(|(_, event)| event.sessions.iter().find(|summary| summary.key == key(0)))
        .unwrap();
    assert_eq!(last_child.parent, Some(key(1)));
    assert_eq!(
        apply_all(emitted.iter().map(|(_, event)| event))[&key(0)].parent,
        Some(key(1))
    );
}

#[test]
fn an_ended_session_says_why_until_it_resumes() {
    let event = |index: u64, body| SessionEvent {
        id: format!("end-{index}"),
        timestamp: Timestamp::from_micros(index),
        body,
        ..scripted(0)
    };
    let ended = [
        event(1, EventBody::TurnStarted(TurnStarted::default())),
        event(
            2,
            EventBody::SessionEnded(SessionEnded {
                reason: Some("logout".to_owned()),
            }),
        ),
    ];
    let (_, finals) = commit_each(&ended);
    assert_eq!(finals[0].status, SessionStatus::Ended);
    assert_eq!(finals[0].end_reason.as_deref(), Some("logout"));
    assert_eq!(finals[0].last_event_kind, EventKind::SessionEnded);

    // A resumed session is no longer Ended, so the old reason no longer shows.
    let resumed: Vec<_> = ended
        .into_iter()
        .chain([event(
            3,
            EventBody::SessionStarted(SessionStarted::default()),
        )])
        .collect();
    let (_, finals) = commit_each(&resumed);
    assert_eq!(finals[0].status, SessionStatus::Idle);
    assert_eq!(finals[0].end_reason, None);
    assert_eq!(finals[0].last_event_kind, EventKind::SessionStarted);
}

#[test]
fn the_serialized_summary_matches_the_generated_type() {
    let (_, finals) = commit_each(&script(3 * SESSIONS));
    let json = serde_json::to_value(&finals[0]).unwrap();
    // Every field is always present, so the UI can read `null` instead of a missing key.
    let fields: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
    assert_eq!(fields.len(), 19, "{fields:?}");
    assert_eq!(json["last_event_kind"], "attention.requested");
    assert!(json["end_reason"].is_null());
    assert_eq!(json["status"], "needs_you");
    assert_eq!(json["key"]["source"], "claude-code");
    assert!(json["status_since"].is_u64());
}

/// A database at `dir` with `events` stored, as the ingest server would leave it.
fn stored(dir: &Path, events: &[SessionEvent]) -> std::path::PathBuf {
    let path = dir.join("nakama.db");
    let mut store = Store::open(&path).unwrap();
    store.append_all(events).unwrap();
    path
}

#[test]
fn the_commands_read_sessions_from_the_store() {
    let dir = TempDir::new().unwrap();
    let events = script(40);
    let path = stored(dir.path(), &events);
    let expected: Vec<_> = Store::open(&path)
        .unwrap()
        .sessions()
        .unwrap()
        .iter()
        .map(SessionSummary::from)
        .collect();

    let app = mock_app();
    app.manage(SessionReader::open(&path, Arc::default()));

    let listed = async_runtime::block_on(list_sessions(app.state())).unwrap();
    assert_eq!(listed, expected);
    assert_eq!(listed.len(), SESSIONS);
    // Most recently active first.
    assert!(
        listed
            .windows(2)
            .all(|pair| pair[0].last_event_at >= pair[1].last_event_at)
    );

    let one = async_runtime::block_on(get_session(app.state(), key(3))).unwrap();
    assert_eq!(
        one.as_ref(),
        expected.iter().find(|summary| summary.key == key(3))
    );
    let missing = async_runtime::block_on(get_session(app.state(), key(99))).unwrap();
    assert_eq!(missing, None);
}

#[test]
fn the_commands_see_new_commits_while_the_writer_holds_its_connection() {
    let dir = TempDir::new().unwrap();
    let path = stored(dir.path(), &script(SESSIONS));
    let reader = SessionReader::open(&path, Arc::default());
    let mut writer = Store::open(&path).unwrap();

    let before = async_runtime::block_on(reader.get(key(0)))
        .unwrap()
        .unwrap();
    writer.append(&scripted(SESSIONS)).unwrap();
    let after = async_runtime::block_on(reader.get(key(0)))
        .unwrap()
        .unwrap();

    assert_eq!(before.status, SessionStatus::Working);
    assert!(after.running_tool.is_some());
    assert!(after.last_event_at > before.last_event_at);
}

#[test]
fn the_commands_report_a_missing_database() {
    let app = mock_app();
    app.manage(SessionReader::unavailable());

    assert_eq!(
        async_runtime::block_on(list_sessions(app.state())),
        Err(SessionsError::Unavailable)
    );
    assert_eq!(
        async_runtime::block_on(get_session(app.state(), key(0))),
        Err(SessionsError::Unavailable)
    );
}

#[test]
fn the_error_serializes_with_its_kind() {
    assert_eq!(
        serde_json::to_value(SessionsError::Unavailable).unwrap(),
        serde_json::json!({ "kind": "unavailable" })
    );
    assert_eq!(
        serde_json::to_value(SessionsError::Storage {
            message: "disk I/O error".to_owned()
        })
        .unwrap(),
        serde_json::json!({ "kind": "storage", "message": "disk I/O error" })
    );
}

/// How long the end-to-end test waits for the final state before it fails, instead of hanging.
/// Only a limit: the test passes as soon as the state arrives.
const ARRIVAL_LIMIT: Duration = Duration::from_secs(60);

// The whole path on the real clock: 500 events through the socket, the ingest server's commits,
// the bridge's coalescing. The count is checked against the time the events took to go out, so
// a slow machine makes the test slower, never flaky: events are at least one interval apart.
#[test]
fn events_through_the_socket_reach_the_ui_coalesced() {
    let dir = TempDir::new().unwrap();
    let config = IngestConfig::new(dir.path().join("nakama.sock"), dir.path().join("nakama.db"));
    let ingest::Startup::Bound(server) = ingest::bind(Some(config.clone())) else {
        panic!("bind failed");
    };
    let (emitted, received) = std_mpsc::channel();
    let running = ingest::start(
        server,
        // No worktree resolution here: these events name made-up folders.
        changes(&SessionReader::unavailable(), move |changed| {
            let _ = emitted.send((std::time::Instant::now(), changed));
        }),
    );

    let events = script(500);
    let mut stream = UnixStream::connect(&config.socket_path).unwrap();
    for event in &events {
        stream
            .write_all(&encode_batch(&Batch::from(event.clone())).unwrap())
            .unwrap();
    }
    drop(stream);

    let (_, finals) = commit_each(&events);
    let finals = by_key(finals);
    let mut shown = HashMap::new();
    let mut times = Vec::new();
    while shown != finals {
        let (at, changed) = received
            .recv_timeout(ARRIVAL_LIMIT)
            .expect("the final state never arrived");
        times.push(at);
        for summary in changed.sessions {
            shown.insert(summary.key.clone(), summary);
        }
    }
    running.stop();

    let span = *times.last().unwrap() - times[0];
    let most = span.as_millis() / INTERVAL.as_millis() + 1;
    assert!(
        times.len() as u128 <= most,
        "{} UI events in {span:?}",
        times.len()
    );
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= INTERVAL);
    }

    // The commands read the same state from the database.
    let reader = SessionReader::open(&config.database_path, Arc::default());
    let listed = async_runtime::block_on(reader.list()).unwrap();
    assert_eq!(by_key(listed), finals);
}

/// The `session.started` of session 0 in `project` (or, from an older helper, with only its
/// `cwd`).
fn start_event(project: Option<&Path>, cwd: &Path) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: "e-start".to_owned(),
        timestamp: Timestamp::from_micros(1_000),
        session: key(0),
        tool: ReportingTool::ClaudeCode,
        pid: None,
        cwd: Some(cwd.display().to_string()),
        project_dir: project.map(|project| project.display().to_string()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::SessionStarted(SessionStarted::default()),
    }
}

fn started_in(project: Option<&Path>, cwd: &Path) -> SessionState {
    nakama_core::reducer::reduce(None, &start_event(project, cwd))
}

/// Writes a linked worktree of `<root>/repos/app` at `<root>/repos/app-feature` on `branch`, as
/// `git worktree add` lays it out; returns (main, worktree, its HEAD file).
fn linked_worktree(root: &Path, branch: &str) -> (PathBuf, PathBuf, PathBuf) {
    let main = root.join("repos/app");
    let folder = root.join("repos/app-feature");
    let git_dir = main.join(".git/worktrees/app-feature");
    std::fs::create_dir_all(&git_dir).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(git_dir.join("commondir"), "../..\n").unwrap();
    std::fs::write(git_dir.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", git_dir.display()),
    )
    .unwrap();
    (main, folder, git_dir.join("HEAD"))
}

/// Worktrees with a running resolver, and the folders it reports as changed.
fn resolving() -> (Arc<Worktrees>, std_mpsc::Receiver<PathBuf>) {
    let worktrees = Arc::new(Worktrees::start());
    let (sender, receiver) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    (worktrees, receiver)
}

const RESOLVE_WAIT: Duration = Duration::from_secs(10);

#[test]
fn a_session_in_a_linked_worktree_carries_its_main_worktree_once_resolved() {
    let dir = TempDir::new().unwrap();
    let (main, folder, _) = linked_worktree(dir.path(), "feature");
    let (worktrees, resolved) = resolving();

    // The session ran `cd src`: the worktree comes from the project folder, not the cwd. The
    // first lookup does not wait for the disk.
    let state = started_in(Some(&folder), &folder.join("src"));
    assert_eq!(SessionSummary::resolved(&state, &worktrees).project, None);
    assert_eq!(resolved.recv_timeout(RESOLVE_WAIT).unwrap(), folder);
    let project = SessionSummary::resolved(&state, &worktrees)
        .project
        .unwrap();
    assert_eq!(project.path, main.display().to_string());
    assert_eq!(
        project.worktree,
        Some(Worktree {
            name: "app-feature".to_owned(),
            branch: Some("feature".to_owned()),
        })
    );

    // The main worktree shares its key; so does an older helper's session, placed by its cwd.
    let in_main = started_in(Some(&main), &main);
    SessionSummary::resolved(&in_main, &worktrees);
    resolved.recv_timeout(RESOLVE_WAIT).unwrap();
    let main_project = SessionSummary::resolved(&in_main, &worktrees)
        .project
        .unwrap();
    assert_eq!(main_project.key, project.key);
    assert_eq!(main_project.worktree, None);
    let older = SessionSummary::resolved(&started_in(None, &folder), &worktrees).project;
    assert_eq!(older.map(|older| older.key), Some(project.key));
}

/// A resolver held at a gate until the test opens it, so a test can tell "before the folder was
/// resolved" from "after" without racing the resolver threads. Each test has its own gate.
macro_rules! gated_resolver {
    ($name:ident, $gate:ident) => {
        static $gate: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
        fn $name(
            folder: &Path,
        ) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
            while !*$gate.lock().unwrap() {
                std::thread::sleep(Duration::from_millis(2));
            }
            nakama_core::worktree::resolve_folder(folder)
        }
    };
}

/// Replaces `path` whole, as git does (write elsewhere, then rename), so a reader never sees it
/// half written.
fn replace(path: &Path, text: &str) {
    let staged = path.with_extension("lock");
    std::fs::write(&staged, text).unwrap();
    std::fs::rename(&staged, path).unwrap();
}

#[test]
fn list_never_waits_and_rereads_branches() {
    gated_resolver!(resolve, GATE);
    let dir = TempDir::new().unwrap();
    let (_, folder, head) = linked_worktree(dir.path(), "one");
    let path = stored(dir.path(), &[start_event(Some(&folder), &folder)]);
    let worktrees = Arc::new(Worktrees::start_with(resolve, Duration::from_secs(60)));
    let (sender, resolved) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    let reader = SessionReader::open(&path, worktrees);
    let branch = |reader: &SessionReader| {
        async_runtime::block_on(reader.list()).unwrap()[0]
            .project
            .as_ref()
            .and_then(|project| project.worktree.as_ref())
            .and_then(|worktree| worktree.branch.clone())
    };

    // The resolver is held: listing returns at once, without the folder.
    let started = std::time::Instant::now();
    assert_eq!(branch(&reader), None);
    assert!(
        started.elapsed() < RESOLVE_WAIT,
        "list waited for the resolver"
    );
    *GATE.lock().unwrap() = true;
    resolved.recv_timeout(RESOLVE_WAIT).unwrap();
    assert_eq!(branch(&reader).as_deref(), Some("one"));

    // `git switch` in an idle worktree: listing queues a re-read, and the next list shows it.
    replace(&head, "ref: refs/heads/two\n");
    branch(&reader);
    resolved.recv_timeout(RESOLVE_WAIT).unwrap();
    assert_eq!(branch(&reader).as_deref(), Some("two"));
}

#[test]
fn a_resolved_folder_sends_its_sessions_again() {
    gated_resolver!(resolve, GATE);
    let dir = TempDir::new().unwrap();
    let (main, folder, _) = linked_worktree(dir.path(), "feature");
    let event = start_event(Some(&folder), &folder);
    let path = stored(dir.path(), std::slice::from_ref(&event));
    let worktrees = Arc::new(Worktrees::start_with(resolve, Duration::from_secs(60)));
    let reader = SessionReader::open(&path, worktrees);
    let (emitted, received) = std_mpsc::channel();
    let mut on_change = changes(&reader, move |changed| {
        let _ = emitted.send(changed);
    });

    // What the store thread does after a commit: hand over the changed state, at once.
    on_change(vec![nakama_core::reducer::reduce(None, &event)]);
    let first = received.recv_timeout(RESOLVE_WAIT).expect("sent at once");
    assert_eq!(
        first.sessions[0].project, None,
        "sent before the folder resolved"
    );

    *GATE.lock().unwrap() = true;
    let again = received.recv_timeout(RESOLVE_WAIT).expect("sent again");
    assert_eq!(again.sessions.len(), 1);
    let project = again.sessions[0].project.clone().unwrap();
    assert_eq!(project.path, main.display().to_string());
}

#[test]
fn a_session_only_listed_is_sent_again_when_its_folder_resolves() {
    gated_resolver!(resolve, GATE);
    let dir = TempDir::new().unwrap();
    let (main, folder, _) = linked_worktree(dir.path(), "feature");
    let path = stored(dir.path(), &[start_event(Some(&folder), &folder)]);
    let worktrees = Arc::new(Worktrees::start_with(resolve, Duration::from_secs(60)));
    let reader = SessionReader::open(&path, worktrees);
    let (emitted, received) = std_mpsc::channel();
    let _on_change = changes(&reader, move |changed| {
        let _ = emitted.send(changed);
    });

    // An idle session: nothing is committed, the UI only lists it.
    let listed = async_runtime::block_on(reader.list()).unwrap();
    assert_eq!(listed[0].project, None);
    *GATE.lock().unwrap() = true;
    let again = received.recv_timeout(RESOLVE_WAIT).expect("sent again");
    assert_eq!(again.sessions[0].key, key(0));
    assert_eq!(
        again.sessions[0]
            .project
            .as_ref()
            .map(|project| project.path.clone()),
        Some(main.display().to_string())
    );
}

/// Session 0's state after its first event, and after its first `count` events.
fn session_zero(count: usize) -> (SessionState, SessionState) {
    let events: Vec<_> = (0..count * SESSIONS).map(scripted).collect();
    let (changes, _) = commit_each(&events);
    let of_zero =
        |change: &Vec<SessionState>| change.iter().find(|state| *state.key() == key(0)).cloned();
    let older = changes.iter().find_map(of_zero).unwrap();
    let newer = changes.iter().rev().find_map(of_zero).unwrap();
    assert!(newer.last_event_key() > older.last_event_key());
    (older, newer)
}

#[test]
fn an_older_state_never_replaces_a_newer_one() {
    let (older, newer) = session_zero(3);
    let newest = |events: &[(Duration, SessionsChanged)]| {
        apply_all(events.iter().map(|(_, event)| event))
            .remove(&key(0))
            .unwrap()
    };
    let newer_summary = SessionSummary::from(&newer);

    // Newer then older within one interval, after another session's event opened it.
    let (opener, _) = commit_each(&[scripted(1)]);
    let opener = opener.into_iter().flatten().next().unwrap();
    let emitted = coalesce_messages(
        vec![
            Change::Committed(vec![opener]),
            Change::Committed(vec![newer.clone()]),
            Change::Committed(vec![older.clone()]),
        ],
        Duration::ZERO,
    );
    assert_eq!(newest(&emitted), newer_summary);

    // A state read for a command before a newer commit, arriving after it, then the folder
    // resolving: what is sent again is the newer state.
    let folder = PathBuf::from(project_folder(newer.facts()).unwrap());
    let emitted = coalesce_messages(
        vec![
            Change::Committed(vec![newer]),
            Change::Seen(vec![older]),
            Change::Resolved(folder),
        ],
        Duration::from_millis(1),
    );
    assert_eq!(emitted.len(), 2, "the commit, then the resend");
    assert_eq!(newest(&emitted), newer_summary);
}

#[test]
fn a_resolved_folder_resends_only_its_sessions() {
    let events: Vec<_> = (0..SESSIONS).map(scripted).collect();
    let (changes, _) = commit_each(&events);
    let states: Vec<SessionState> = changes.into_iter().flatten().collect();
    // Sessions 0, 3 and 6 are in `/work/project-0`; one of them was only listed.
    let (committed, listed): (Vec<_>, Vec<_>) =
        states.into_iter().partition(|state| *state.key() != key(6));
    let emitted = coalesce_messages(
        vec![
            Change::Committed(committed),
            Change::Seen(listed),
            Change::Resolved(PathBuf::from("/work/project-0")),
            Change::Resolved(PathBuf::from("/work/nowhere")),
        ],
        Duration::from_millis(1),
    );
    let mut resent: Vec<_> = emitted[1]
        .1
        .sessions
        .iter()
        .map(|summary| summary.key.id.clone())
        .collect();
    resent.sort();
    assert_eq!(resent, ["s0", "s3", "s6"]);
    assert_eq!(emitted.len(), 2);
}

/// The resolver starts on a folder only once it is queued. If the states a command read are
/// already reported by then, the change events index those sessions before the folder's answer can
/// arrive, and send them again when it does. This resolver records, as it starts on each folder,
/// whether that report was on the channel.
macro_rules! checking_resolver {
    ($name:ident, $seen:ident, $reported:ident, $calls:ident) => {
        static $seen: std::sync::Mutex<Option<mpsc::UnboundedReceiver<Change>>> =
            std::sync::Mutex::new(None);
        static $reported: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        static $calls: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());
        fn $name(
            folder: &Path,
        ) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
            if let Some(receiver) = $seen.lock().unwrap().as_mut() {
                while let Ok(change) = receiver.try_recv() {
                    if matches!(change, Change::Seen(_)) {
                        $reported.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            }
            let reported = $reported.load(std::sync::atomic::Ordering::SeqCst);
            $calls.lock().unwrap().push(reported);
            nakama_core::worktree::resolve_folder(folder)
        }
    };
}

/// Sessions 0..count, each started in its own folder under `root`.
fn in_own_folders(root: &Path, count: usize) -> Vec<SessionEvent> {
    (0..count)
        .map(|index| {
            let folder = root.join(format!("repos/app-{index}"));
            std::fs::create_dir_all(&folder).unwrap();
            let mut event = start_event(Some(&folder), &folder);
            event.session = key(index);
            event.id = format!("e-start-{index}");
            event
        })
        .collect()
}

/// A reader on `path` whose command reads are reported to a channel the test holds.
fn reporting_reader(
    path: &Path,
    resolver: nakama_core::worktree::Resolver,
) -> (
    SessionReader,
    mpsc::UnboundedSender<Change>,
    mpsc::UnboundedReceiver<Change>,
) {
    let reader = SessionReader::open(
        path,
        Arc::new(Worktrees::start_with(resolver, Duration::from_secs(60))),
    );
    let (sender, receiver) = mpsc::unbounded_channel();
    reader.seen.set(sender.downgrade()).unwrap();
    (reader, sender, receiver)
}

fn wait_for_calls(calls: &std::sync::Mutex<Vec<bool>>, count: usize) -> Vec<bool> {
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    loop {
        let seen = calls.lock().unwrap().clone();
        if seen.len() >= count {
            return seen;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the resolver never ran"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn list_reports_its_sessions_before_queueing_their_folders() {
    checking_resolver!(resolve, SEEN, REPORTED, CALLS);
    const COUNT: usize = 50;
    let dir = TempDir::new().unwrap();
    let path = stored(dir.path(), &in_own_folders(dir.path(), COUNT));
    let (reader, _sender, receiver) = reporting_reader(&path, resolve);
    *SEEN.lock().unwrap() = Some(receiver);

    async_runtime::block_on(reader.list()).unwrap();
    let calls = wait_for_calls(&CALLS, COUNT);
    assert!(calls.iter().all(|reported| *reported), "{calls:?}");
}

#[test]
fn get_reports_its_session_before_queueing_its_folder() {
    checking_resolver!(resolve, SEEN, REPORTED, CALLS);
    let dir = TempDir::new().unwrap();
    let path = stored(dir.path(), &in_own_folders(dir.path(), 1));
    let (reader, _sender, receiver) = reporting_reader(&path, resolve);
    *SEEN.lock().unwrap() = Some(receiver);

    async_runtime::block_on(reader.get(key(0))).unwrap();
    assert_eq!(wait_for_calls(&CALLS, 1), [true]);
}

#[test]
fn a_session_resumed_in_another_folder_is_resent_for_its_new_folder() {
    // `claude --resume <id>` from another folder: the newer `session.started` moves the project
    // folder (and the session out of the old folder's index).
    let resumed = |folder: &str, micros: u64, state: Option<SessionState>| {
        let mut event = start_event(Some(Path::new(folder)), Path::new(folder));
        event.id = format!("e-{micros}");
        event.timestamp = Timestamp::from_micros(micros);
        nakama_core::reducer::reduce(state, &event)
    };
    let first = resumed("/work/a", 1_000, None);
    let moved = resumed("/work/b", 2_000, Some(first.clone()));
    assert_eq!(project_folder(moved.facts()), Some("/work/b"));

    // Each message in an interval of its own: two commits, then the two folders resolving.
    let emitted = coalesce_messages(
        vec![
            Change::Committed(vec![first]),
            Change::Committed(vec![moved]),
            Change::Resolved(PathBuf::from("/work/a")),
            Change::Resolved(PathBuf::from("/work/b")),
        ],
        INTERVAL * 2,
    );
    let folders: Vec<_> = emitted
        .iter()
        .map(|(_, event)| event.sessions[0].project_dir.clone().unwrap())
        .collect();
    // The old folder resends nothing; the new one resends the session.
    assert_eq!(folders, ["/work/a", "/work/b", "/work/b"]);
}
