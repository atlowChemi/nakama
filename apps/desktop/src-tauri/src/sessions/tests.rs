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
            ..Default::default()
        }),
        2 => EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: Some("rm -rf build".to_owned()),
                message: None,
            },
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }),
        3 => EventBody::ToolFinished(ToolFinished {
            tool_use_id: None,
            tool_name: "Bash".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: None,
            ..Default::default()
        }),
        _ => EventBody::TurnFinished(TurnFinished {
            last_message_preview: Some(format!("done {index}")),
            ..TurnFinished::default()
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

/// [`coalesce_in_virtual_time`] with any messages; sessions are indexed under their folders, as
/// in the app.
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
            |state: &SessionState| Some(SessionSummary::from(state)),
            |state: &SessionState| Places::default().folders(state),
            move |changed| {
                emitted.send((start.elapsed(), changed)).unwrap();
            },
            |_| {},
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
            ..Default::default()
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
fn summaries_carry_the_details_rail_facts() {
    let event = |index: u64, body| SessionEvent {
        id: format!("rail-{index}"),
        timestamp: Timestamp::from_micros(index),
        body,
        ..scripted(0)
    };
    let started = event(
        1,
        EventBody::SessionStarted(SessionStarted {
            transcript_path: Some("/work/.claude/projects/p/s0.jsonl".to_owned()),
            permission_mode: Some("plan".to_owned()),
            effort: Some("high".to_owned()),
            ..SessionStarted::default()
        }),
    );
    let (_, finals) = commit_each(std::slice::from_ref(&started));
    let open = &finals[0];
    assert_eq!(open.permission_mode.as_deref(), Some("plan"));
    assert_eq!(open.effort.as_deref(), Some("high"));
    assert_eq!(
        open.transcript_path.as_deref(),
        Some("/work/.claude/projects/p/s0.jsonl")
    );
    // Open, Claude Code's own PID: liveness follows it.
    assert_eq!(
        open.process,
        Some(SessionProcess {
            pid: 4242,
            liveness: ProcessLiveness::Running
        })
    );

    let ended = |reason: &str| {
        let end = event(
            2,
            EventBody::SessionEnded(SessionEnded {
                reason: Some(reason.to_owned()),
            }),
        );
        commit_each(&[started.clone(), end]).1[0].process
    };
    // Ended by its exit, or for another reason (a process that may host the next session).
    assert_eq!(
        ended(nakama_core::liveness::PROCESS_EXITED_REASON).map(|process| process.liveness),
        Some(ProcessLiveness::Exited)
    );
    assert_eq!(
        ended("clear").map(|process| process.liveness),
        Some(ProcessLiveness::Unknown)
    );

    // Another agent's PID may be a short-lived shell: not followed.
    let other = SessionEvent {
        tool: ReportingTool::OtherAgent {
            name: "OpenCode".to_owned(),
        },
        ..started.clone()
    };
    assert_eq!(
        commit_each(&[other]).1[0]
            .process
            .map(|process| process.liveness),
        Some(ProcessLiveness::Unknown)
    );
    // Liveness does not run, or could not watch it: not followed either.
    let mut store = Store::open_in_memory().unwrap();
    store.append(&started).unwrap();
    let state = &store.sessions().unwrap()[0];
    let liveness = |places: &Places| {
        SessionSummary::resolved(state, places)
            .process
            .map(|process| process.liveness)
    };
    assert_eq!(
        liveness(&Places::default().following(Arc::default())),
        Some(ProcessLiveness::Unknown)
    );
    assert_eq!(liveness(&Places::default()), Some(ProcessLiveness::Running));

    // No PID: no process.
    let no_pid = SessionEvent {
        pid: None,
        ..started
    };
    assert_eq!(commit_each(&[no_pid]).1[0].process, None);
}

#[test]
fn the_serialized_summary_matches_the_generated_type() {
    let (_, finals) = commit_each(&script(3 * SESSIONS));
    let json = serde_json::to_value(&finals[0]).unwrap();
    // Every field is always present, so the UI can read `null` instead of a missing key.
    let fields: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
    assert_eq!(fields.len(), 29, "{fields:?}");
    assert_eq!(
        json["process"],
        serde_json::json!({ "pid": 4242, "liveness": "running" })
    );
    assert!(json["permission_mode"].is_null());
    assert!(json["effort"].is_null());
    assert!(json["transcript_path"].is_null());
    assert_eq!(json["subagents"], serde_json::json!([]));
    // Needs you: never Unread (FR-18b), and no message yet.
    assert_eq!(json["unread"], false);
    assert!(json["last_message_at"].is_null());
    assert_eq!(json["last_event_kind"], "attention.requested");
    // The wait, with who waits (HKH-3); the main agent's has no sub-agent.
    assert_eq!(json["attentions"][0], json["attention"]);
    assert!(json["attention"]["agent_id"].is_null());
    assert!(json["attention"]["mcp_server"].is_null());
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
    // No worktree resolution here: these events name made-up folders.
    let (on_change, on_removed) = changes(
        &SessionReader::unavailable(),
        move |changed| {
            let _ = emitted.send((std::time::Instant::now(), changed));
        },
        |_| {},
    );
    let running = ingest::start(server, on_change, on_removed);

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
    git_directory(&main);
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
    assert_eq!(
        SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees))).project,
        None
    );
    assert_eq!(resolved.recv_timeout(RESOLVE_WAIT).unwrap(), folder);
    let project = SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees)))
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
    SessionSummary::resolved(&in_main, &Places::new(Arc::clone(&worktrees)));
    resolved.recv_timeout(RESOLVE_WAIT).unwrap();
    let main_project = SessionSummary::resolved(&in_main, &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(main_project.key, project.key);
    assert_eq!(main_project.worktree, None);
    let older = SessionSummary::resolved(
        &started_in(None, &folder),
        &Places::new(Arc::clone(&worktrees)),
    )
    .project;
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
    let (mut on_change, _on_removed) = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );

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
    let _callbacks = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );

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
fn visible_summaries_only_read() {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn counting(
        _folder: &Path,
    ) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
        CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(nakama_core::worktree::Unreadable)
    }
    let dir = TempDir::new().unwrap();
    let path = stored(dir.path(), &in_own_folders(dir.path(), 5));
    let (reader, _sender, mut receiver) = reporting_reader(&path, counting);

    let calls = || CALLS.load(std::sync::atomic::Ordering::SeqCst);
    let summaries = async_runtime::block_on(reader.visible_summaries()).unwrap();
    assert_eq!(summaries.len(), 5);
    // Nothing handed to the change events.
    assert!(receiver.try_recv().is_err());
    // Each unknown folder is looked at once, as any summary does; none is queued again.
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    while calls() < 5 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    async_runtime::block_on(reader.visible_summaries()).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(calls(), 5);
    // `list` does both, which is what the startup count must not repeat.
    async_runtime::block_on(reader.list()).unwrap();
    assert!(matches!(receiver.try_recv(), Ok(Change::Seen(_))));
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
    // folder.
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
    // The old folder resends nothing (a terminal session is placed by its project folder
    // alone); the new one resends the session.
    assert_eq!(folders, ["/work/a", "/work/b", "/work/b"]);
}

/// Event `id` of Claude Desktop session 0 at `micros`, working in `cwd`, with `project` as its
/// project folder when it starts the session.
/// The host session id a Claude Desktop session's events carry.
const DESKTOP_HOST: &str = "local_0";

fn worked_in(id: &str, micros: u64, project: Option<&Path>, cwd: &Path) -> SessionEvent {
    let mut event = start_event(project, cwd);
    event.id = id.to_owned();
    event.timestamp = Timestamp::from_micros(micros);
    event.host_session_id = Some(DESKTOP_HOST.to_owned());
    if project.is_none() {
        event.body = EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some(id.to_owned()),
            tool_name: "Bash".to_owned(),
            summary: None,
            ..Default::default()
        });
    }
    event
}

/// Event `id` of Claude Desktop session 0 at `micros`: a tool call whose shell is in `cwd` and
/// whose input names `folders` (spec question Q83), as the helper reads them from a `cd` at the
/// start of a command, a file's folder or a search's folder.
fn calling(id: &str, micros: u64, cwd: &Path, folders: &[&Path]) -> SessionEvent {
    let mut event = worked_in(id, micros, None, cwd);
    event.body = EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        folders: folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect(),
        ..Default::default()
    });
    event
}

/// A git directory at `<folder>/.git`, as git takes one: `HEAD`, `objects` and `refs`.
fn git_directory(folder: &Path) {
    std::fs::create_dir_all(folder.join(".git/objects")).unwrap();
    std::fs::create_dir_all(folder.join(".git/refs/heads")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
}

/// A main worktree at `<root>/<name>`, with a `.git` directory.
fn repository(root: &Path, name: &str) -> PathBuf {
    let main = root.join(name);
    git_directory(&main);
    main
}

/// Waits until `worktrees` has an answer for every folder.
fn resolve_all(worktrees: &Worktrees, folders: &[&Path]) {
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    while !folders.iter().all(|folder| worktrees.get(folder).is_some()) {
        assert!(
            std::time::Instant::now() < deadline,
            "the folders never resolved"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every order of `items`.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(index);
        for mut tail in permutations(&rest) {
            tail.insert(0, item.clone());
            all.push(tail);
        }
    }
    all
}

#[test]
fn a_desktop_session_outside_any_repository_joins_one_and_never_changes_card() {
    // Claude Desktop: the project folder is a per-session folder outside any repository. The
    // session first works in a subfolder of a linked worktree of `app`, later in `other`, and back
    // in its own folder.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let (main, worktree, _) = linked_worktree(dir.path(), "feature");
    let inside = worktree.join("services/api");
    std::fs::create_dir_all(&inside).unwrap();
    let other = repository(dir.path(), "repos/other");
    let events = [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &inside),
        worked_in("e3", 3_000, None, &other),
        worked_in("e4", 4_000, None, &scratch),
    ];
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &inside, &other, &main]);
    let key_of = |folder: &Path| worktrees.get(folder).unwrap().key.display().to_string();
    let (scratch_key, app_key, other_key) = (key_of(&scratch), key_of(&main), key_of(&other));

    for order in permutations(&events) {
        let ids: Vec<_> = order.iter().map(|event| event.id.as_str()).collect();
        let places = Places::new(Arc::clone(&worktrees));
        let mut state = None;
        let mut card: Option<String> = None;
        for event in &order {
            let next = nakama_core::reducer::reduce(state, event);
            let project = SessionSummary::resolved(&next, &places).project.unwrap();
            match &card {
                Some(card) => assert_eq!(&project.key, card, "changed card: {ids:?}"),
                None if project.key != scratch_key => card = Some(project.key),
                None => {}
            }
            state = Some(next);
        }
        // The repository of the first event to arrive that worked in one.
        let first = order
            .iter()
            .find_map(|event| match event.id.as_str() {
                "e2" => Some(&app_key),
                "e3" => Some(&other_key),
                _ => None,
            })
            .unwrap();
        assert_eq!(card.as_ref(), Some(first), "{ids:?}");
    }

    // In arrival order, the row carries the worktree it joined through.
    let places = Places::new(Arc::clone(&worktrees));
    let mut state = None;
    for event in &events {
        state = Some(nakama_core::reducer::reduce(state, event));
    }
    let project = SessionSummary::resolved(&state.unwrap(), &places)
        .project
        .unwrap();
    assert_eq!(project.path, main.display().to_string());
    assert_eq!(
        project.worktree.map(|worktree| worktree.name).as_deref(),
        Some("app-feature")
    );
}

#[test]
fn a_desktop_session_that_only_cds_into_a_repository_joins_it() {
    // Desktop resets the shell to the session's own folder after every command, so every `cwd`
    // is that folder; the session ran `cd <app> && git status`, which names `app`.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir.path(), "repos/app");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        calling("e2", 2_000, &scratch, &[&app]),
        worked_in("e3", 3_000, None, &scratch),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let places = Places::new(Arc::clone(&worktrees));
    let project = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(project.path, app.display().to_string());
    assert_eq!(places.folders(&state), [scratch, app]);
}

#[test]
fn a_desktop_session_that_only_reads_a_file_in_a_repository_joins_it() {
    // `Read <app>/src/x.rs`: the helper names the file's folder, `<app>/src`.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir.path(), "repos/app");
    let source = app.join("src");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("x.rs"), "fn main() {}\n").unwrap();
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        calling("e2", 2_000, &scratch, &[&source]),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &source, &app]);
    let project = SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(
        project.key,
        worktrees.get(&app).unwrap().key.display().to_string()
    );
    assert_eq!(project.path, app.display().to_string());
}

#[test]
fn relative_and_unexpanded_folders_place_nothing() {
    // The helper never sends these; a producer that did would still not move the session: a
    // relative folder is never looked up on disk.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let mut event = calling("e2", 2_000, &scratch, &[]);
    if let EventBody::ToolStarted(started) = &mut event.body {
        started.folders = ["repos/app", "~/repos/app", "$HOME/repos/app"]
            .map(str::to_owned)
            .to_vec();
    }
    let mut state = None;
    for event in [worked_in("e1", 1_000, Some(&scratch), &scratch), event] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let (worktrees, _) = resolving();
    resolve_all(
        &worktrees,
        &[
            &scratch,
            Path::new("repos/app"),
            Path::new("~/repos/app"),
            Path::new("$HOME/repos/app"),
        ],
    );
    let project = SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(project.path, scratch.display().to_string());
}

#[test]
fn claudes_own_folders_and_ignored_ones_never_place_a_session() {
    // A fake home: a plugin marketplace cloned with git under `~/.claude`, a `~/.claude` kept in
    // git, a git checkout under Desktop's support folder, a config folder elsewhere
    // (`CLAUDE_CONFIG_DIR`) in git, and an ignored repository. The session reads a skill, its
    // memory and a reference in each before it works in `app`: it joins `app`.
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    let scratch = home.join("Library/Application Support/Claude/scratch-workspaces/s1");
    std::fs::create_dir_all(&scratch).unwrap();
    let marketplace = repository(&home, ".claude/plugins/marketplaces/tools");
    let skills = marketplace.join("skills/review");
    std::fs::create_dir_all(&skills).unwrap();
    git_directory(&home.join(".claude"));
    let memory = home.join(".claude/projects/p/memory");
    std::fs::create_dir_all(&memory).unwrap();
    let desktop = repository(&home, "Library/Application Support/Claude/checkout");
    let config = repository(dir.path(), "config/claude");
    let ignored = repository(dir.path(), "repos/ignored");
    let app = repository(dir.path(), "repos/app");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        calling("e2", 2_000, &scratch, &[&skills]),
        calling("e3", 3_000, &scratch, &[&memory]),
        calling("e4", 4_000, &scratch, &[&desktop]),
        calling("e5", 5_000, &scratch, &[&config]),
        calling("e6", 6_000, &scratch, &[&ignored]),
        calling("e7", 7_000, &scratch, &[&app]),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let (worktrees, _) = resolving();
    resolve_all(
        &worktrees,
        &[
            &scratch, &skills, &memory, &desktop, &config, &ignored, &app,
        ],
    );
    let ignore = Arc::new(nakama_core::ignore::Ignore::in_memory(None));
    ignore
        .set(&nakama_core::ignore::IgnoreList {
            folders: vec![ignored.display().to_string()],
            launchers: Vec::new(),
        })
        .unwrap();
    let passing = |ignore: Option<Arc<nakama_core::ignore::Ignore>>| {
        Places::new(Arc::clone(&worktrees))
            .passing_over(claude_folders(Some(&home), Some(&config)), ignore)
    };
    let project = SessionSummary::resolved(&state, &passing(Some(ignore)))
        .project
        .unwrap();
    assert_eq!(project.path, app.display().to_string());

    // Without the ignore list, the ignored repository is the first one left.
    let project = SessionSummary::resolved(&state, &passing(None))
        .project
        .unwrap();
    assert_eq!(project.path, ignored.display().to_string());
    // Without the pass-over, the marketplace clone would have taken the session.
    let project = SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(project.path, marketplace.display().to_string());
}

#[test]
fn claude_folders_are_the_config_folder_and_desktops_support_folder() {
    let home = Path::new("/Users/someone");
    assert_eq!(
        claude_folders(Some(home), None),
        [
            PathBuf::from("/Users/someone/.claude"),
            PathBuf::from("/Users/someone/Library/Application Support/Claude"),
        ]
    );
    assert_eq!(
        claude_folders(Some(home), Some(Path::new("/elsewhere/claude"))).last(),
        Some(&PathBuf::from("/elsewhere/claude"))
    );
    // A relative `CLAUDE_CONFIG_DIR` is not a folder to compare with.
    assert_eq!(
        claude_folders(None, Some(Path::new("claude"))),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn the_first_repository_keeps_the_card_through_a_burst_of_folders() {
    // The folders calls name share the session's most recent slots with its `cwd`s
    // ([`nakama_core::reducer::Seen::CAP`]). The first repository is looked at as it arrives, so
    // the session is on its card before a burst of reads across more folders than are kept,
    // pushes it out of the list; the card holds, and after a restart the saved placement does.
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("data/folders.db");
    let memory = || Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir.path(), "repos/app");
    let others: Vec<PathBuf> = (0..nakama_core::reducer::Seen::<String>::CAP + 4)
        .map(|index| repository(dir.path(), &format!("repos/other-{index:02}")))
        .collect();
    let (worktrees, _) = resolving();
    let mut all: Vec<&Path> = vec![&scratch, &app];
    all.extend(others.iter().map(PathBuf::as_path));
    resolve_all(&worktrees, &all);
    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let mut state = Some(nakama_core::reducer::reduce(
        None,
        &worked_in("e1", 1_000, Some(&scratch), &scratch),
    ));
    let mut events = vec![calling("e2", 2_000, &scratch, &[&app])];
    events.extend(others.iter().enumerate().map(|(index, other)| {
        calling(
            &format!("r{index}"),
            3_000 + index as u64,
            &scratch,
            &[other],
        )
    }));
    for event in &events {
        state = Some(nakama_core::reducer::reduce(state, event));
        let project = SessionSummary::resolved(state.as_ref().unwrap(), &places)
            .project
            .unwrap();
        assert_eq!(project.path, app.display().to_string());
    }
    let state = state.unwrap();
    assert!(
        !state
            .facts()
            .cwds
            .iter()
            .any(|folder| *folder == app.display().to_string()),
        "pushed out of the folders kept"
    );
    assert!(places.flush(RESOLVE_WAIT));
    drop(places);
    let restarted = Places::remembering(Arc::clone(&worktrees), memory());
    let project = SessionSummary::resolved(&state, &restarted)
        .project
        .unwrap();
    assert_eq!(project.path, app.display().to_string());
}

#[test]
fn a_session_placed_by_its_tool_calls_stays_whatever_the_arrival_order() {
    // The session reads a file in `app`, then `cd`s into `other` and works in a plain folder:
    // in every arrival order it lands on the card of the first of them in a repository, as
    // ordered by the events (not by arrival), never changes card once on one, and a restart
    // puts it back there.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    let plain = dir.path().join("downloads");
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    let app = repository(dir.path(), "repos/app");
    let source = app.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let other = repository(dir.path(), "repos/other");
    let events = [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        calling("e2", 2_000, &scratch, &[&plain]),
        calling("e3", 3_000, &scratch, &[&source]),
        calling("e4", 4_000, &scratch, &[&other, &app]),
    ];
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &plain, &source, &other, &app]);
    let key_of = |folder: &Path| worktrees.get(folder).unwrap().key.display().to_string();
    let scratch_key = key_of(&scratch);

    for order in permutations(&events) {
        let ids: Vec<_> = order.iter().map(|event| event.id.as_str()).collect();
        let places = Places::new(Arc::clone(&worktrees));
        let mut state = None;
        let mut card: Option<String> = None;
        for event in &order {
            let next = nakama_core::reducer::reduce(state, event);
            let project = SessionSummary::resolved(&next, &places).project.unwrap();
            match &card {
                Some(card) => assert_eq!(&project.key, card, "changed card: {ids:?}"),
                None if project.key != scratch_key => card = Some(project.key),
                None => {}
            }
            state = Some(next);
        }
        // `e3` (app) when it arrived before `e4`; else `e4`'s folders, `app` first by name.
        assert_eq!(card, Some(key_of(&app)), "{ids:?}");
        let restarted = SessionSummary::resolved(
            state.as_ref().unwrap(),
            &Places::new(Arc::clone(&worktrees)),
        )
        .project
        .unwrap();
        assert_eq!(restarted.key, key_of(&app), "{ids:?}");
    }
}

#[test]
fn a_session_placed_by_a_tool_call_keeps_its_card_after_a_restart() {
    // Joined `app` through a `cd`, then worked in `other`: the saved placement keeps `app` after
    // a restart, even though the new run of the app sees both folders.
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("data/folders.db");
    let memory = || Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir.path(), "repos/app");
    let other = repository(dir.path(), "repos/other");
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app, &other]);
    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        calling("e2", 2_000, &scratch, &[&app]),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
        let _ = SessionSummary::resolved(state.as_ref().unwrap(), &places);
    }
    // `other` arrives with an older timestamp than `app` (a late event): placed already, the
    // session stays.
    let state = nakama_core::reducer::reduce(state, &calling("e0", 1_500, &scratch, &[&other]));
    let project = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(project.path, app.display().to_string());
    assert!(places.flush(RESOLVE_WAIT));
    drop(places);

    let restarted = Places::remembering(Arc::clone(&worktrees), memory());
    let project = SessionSummary::resolved(&state, &restarted)
        .project
        .unwrap();
    assert_eq!(project.path, app.display().to_string());
}

/// Opens [`holds_app`]'s gate.
static APP_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Resolves every folder at once, except those ending in `repos/app`, which wait for
/// [`APP_GATE`].
fn holds_app(
    folder: &Path,
) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
    if folder.ends_with("repos/app") {
        while !*APP_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    nakama_core::worktree::resolve_folder(folder)
}

#[test]
fn a_session_waits_for_an_older_folder_and_lands_where_a_restart_would() {
    // The session worked in `app`, then `other`; `other` resolves first. The session waits on
    // its own folder's card until `app` has been looked at, then joins `app`, as a fresh start
    // with every folder resolved does.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir.path(), "repos/app");
    let other = repository(dir.path(), "repos/other");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &app),
        worked_in("e3", 3_000, None, &other),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let worktrees = Arc::new(Worktrees::start_with(holds_app, Duration::from_secs(60)));
    let (sender, resolved) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    resolve_all(&worktrees, &[&scratch, &other]);
    let places = Places::new(Arc::clone(&worktrees));
    let key_of = |folder: &Path| worktrees.get(folder).unwrap().key.display().to_string();

    // `app` is queued by this lookup, and held.
    let waiting = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(
        waiting.key,
        key_of(&scratch),
        "placed before `app` was looked at"
    );
    assert_eq!(
        places.folders(&state),
        [scratch.clone(), app.clone(), other.clone()],
        "indexed under every folder that can still place it"
    );

    *APP_GATE.lock().unwrap() = true;
    while resolved.recv_timeout(RESOLVE_WAIT).unwrap() != app {}
    let joined = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(joined.key, key_of(&app));
    // Once placed, only the project folder and the folder it joined are indexed.
    assert_eq!(places.folders(&state), [scratch.clone(), app.clone()]);

    // A restart: a new `Places`, every folder resolved.
    let restarted = Places::new(Arc::clone(&worktrees));
    let again = SessionSummary::resolved(&state, &restarted)
        .project
        .unwrap();
    assert_eq!(again.key, joined.key);
}

#[test]
fn a_resume_is_seen_even_when_the_first_start_was_missed() {
    // Nakama connected mid-session: it never saw the first `session.started`. A later resume in
    // another project folder still places the session again.
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("scratch/run-1");
    let second = dir.path().join("scratch/run-2");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let app = repository(dir.path(), "repos/app");
    let other = repository(dir.path(), "repos/other");
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&first, &second, &app, &other]);
    let key_of = |folder: &Path| worktrees.get(folder).unwrap().key.display().to_string();
    let places = Places::new(Arc::clone(&worktrees));
    let mut state = None;
    let mut card = |event: SessionEvent| {
        let next = nakama_core::reducer::reduce(state.take(), &event);
        let key = SessionSummary::resolved(&next, &places)
            .project
            .unwrap()
            .key;
        state = Some(next);
        key
    };

    // Mid-session events only: the project folder is the first cwd seen, `run-1`.
    let mut mid = worked_in("e1", 1_000, None, &first);
    mid.project_dir = Some(first.display().to_string());
    card(mid);
    assert_eq!(card(worked_in("e2", 2_000, None, &app)), key_of(&app));
    // A late start of the same run (older than what was seen) moves nothing.
    assert_eq!(
        card(worked_in("e0", 500, Some(&first), &first)),
        key_of(&app)
    );
    // The resume.
    assert_eq!(
        card(worked_in("e3", 3_000, Some(&second), &second)),
        key_of(&second)
    );
    assert_eq!(card(worked_in("e4", 4_000, None, &other)), key_of(&other));
}

#[test]
fn a_nested_session_joins_the_repository_it_works_in_too() {
    // A `claude -p` started from a Desktop session's shell inherits its host session id; #172
    // marks it nested. It is placed like any session (spec question Q83): started in a folder in
    // no repository, it joins the repository it works in.
    let dir = TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let app = repository(dir.path(), "repos/app");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&notes), &notes),
        worked_in("e2", 2_000, None, &app),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let mut state = state.unwrap();
    state.set_host_link(nakama_core::reducer::HostLink {
        nested: true,
        parent: None,
    });
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&notes, &app]);
    let places = Places::new(Arc::clone(&worktrees));
    let project = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(project.path, app.display().to_string());
    assert_eq!(places.folders(&state), [notes, app]);
}

#[test]
fn a_joined_folder_that_comes_back_as_a_plain_folder_keeps_the_card() {
    // The session joined `app-feature`, a worktree that was deleted since and is shown by its
    // saved answer. It comes back as a plain folder: the session keeps the card it joined.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let feature = dir.path().join("repos/app-feature");
    let database = dir.path().join("data/folders.db");
    let saved = nakama_core::worktree::Saved {
        key: PathBuf::from("/repos/app"),
        path: PathBuf::from("/repos/app"),
        worktree: Some("app-feature".to_owned()),
        branch: Some("feature".to_owned()),
    };
    nakama_core::worktree::Memory::remember(
        &nakama_core::store::FolderMemory::at(database.clone()),
        &feature,
        &saved,
    );
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &feature),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    // A missing folder is looked at again ten retry delays later: 200 ms here.
    let worktrees = Arc::new(Worktrees::start_with_memory(
        nakama_core::worktree::resolve_folder,
        Duration::from_millis(20),
        Some(Box::new(nakama_core::store::FolderMemory::at(database))),
    ));
    resolve_all(&worktrees, &[&scratch, &feature]);
    let places = Places::new(Arc::clone(&worktrees));
    let joined = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(joined.key, "/repos/app");

    std::fs::create_dir_all(&feature).unwrap();
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    while worktrees
        .get(&feature)
        .is_none_or(|resolution| resolution.missing)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "never looked at again"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!worktrees.get(&feature).unwrap().repository);
    let after = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(after, joined, "kept the card it joined");
}

#[test]
fn a_terminal_session_in_a_plain_folder_stays_there_unless_it_works_in_a_repository() {
    // A terminal session in `~/notes` (no repository, no host session id) that reads and edits
    // notes, searches a plain folder and `cd`s around it stays on the `notes` card.
    let dir = TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let drafts = notes.join("drafts");
    let plain = dir.path().join("downloads");
    std::fs::create_dir_all(&drafts).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    let terminal = |event: SessionEvent| SessionEvent {
        host_session_id: None,
        ..event
    };
    let events = [
        terminal(worked_in("e1", 1_000, Some(&notes), &notes)),
        terminal(calling("e2", 2_000, &notes, &[&drafts])),
        terminal(calling("e3", 3_000, &notes, &[&plain])),
        terminal(worked_in("e4", 4_000, None, &plain)),
    ];
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&notes, &drafts, &plain]);
    let places = Places::new(Arc::clone(&worktrees));
    let mut state = None;
    for event in &events {
        state = Some(nakama_core::reducer::reduce(state, event));
        let project = SessionSummary::resolved(state.as_ref().unwrap(), &places)
            .project
            .unwrap();
        assert_eq!(project.path, notes.display().to_string());
    }

    // The same session once it clones something and reads a file in it: it joins the clone.
    let clone = repository(dir.path(), "notes/app");
    let source = clone.join("src");
    std::fs::create_dir_all(&source).unwrap();
    resolve_all(&worktrees, &[&source]);
    let state =
        nakama_core::reducer::reduce(state, &terminal(calling("e5", 5_000, &notes, &[&source])));
    let project = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(project.path, clone.display().to_string());
}

#[test]
fn a_resume_that_moves_the_project_folder_places_the_session_by_its_new_run() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("scratch/run-1");
    let second = dir.path().join("scratch/run-2");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let app = repository(dir.path(), "repos/app");
    let other = repository(dir.path(), "repos/other");
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&first, &second, &app, &other]);
    let key_of = |folder: &Path| worktrees.get(folder).unwrap().key.display().to_string();
    let places = Places::new(Arc::clone(&worktrees));
    let mut state = None;
    let mut card = |event: SessionEvent| {
        let next = nakama_core::reducer::reduce(state.take(), &event);
        let key = SessionSummary::resolved(&next, &places)
            .project
            .unwrap()
            .key;
        state = Some(next);
        key
    };

    card(worked_in("e1", 1_000, Some(&first), &first));
    assert_eq!(card(worked_in("e2", 2_000, None, &app)), key_of(&app));
    // Still the same run: working in `other` does not move it.
    assert_eq!(card(worked_in("e3", 3_000, None, &other)), key_of(&app));
    // A resume in the same project folder keeps it where it was.
    assert_eq!(
        card(worked_in("e4", 4_000, Some(&first), &first)),
        key_of(&app)
    );
    // A resume in another project folder is placed by its own run only: `other`, never `app`
    // (which the session worked in first, in an earlier run).
    assert_eq!(
        card(worked_in("e5", 5_000, Some(&second), &second)),
        key_of(&second)
    );
    assert_eq!(card(worked_in("e6", 6_000, None, &other)), key_of(&other));
    assert_eq!(card(worked_in("e7", 7_000, None, &app)), key_of(&other));
}

#[test]
fn a_project_folder_in_a_repository_is_never_replaced() {
    let dir = TempDir::new().unwrap();
    let app = repository(dir.path(), "repos/app");
    let other = repository(dir.path(), "repos/other");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&app), &other),
        worked_in("e2", 2_000, None, &other),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&app, &other]);
    let project = SessionSummary::resolved(&state.unwrap(), &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(
        project.key,
        worktrees.get(&app).unwrap().key.display().to_string()
    );
}

#[test]
fn an_older_helpers_session_in_a_worktree_subfolder_joins_its_repository() {
    // No `project_dir`, and the first cwd is a folder inside the worktree.
    let dir = TempDir::new().unwrap();
    let (main, worktree, _) = linked_worktree(dir.path(), "feature");
    let inside = worktree.join("services/api");
    std::fs::create_dir_all(&inside).unwrap();
    let state = started_in(None, &inside);
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&inside, &main]);
    let project = SessionSummary::resolved(&state, &Places::new(Arc::clone(&worktrees)))
        .project
        .unwrap();
    assert_eq!(
        project.key,
        worktrees.get(&main).unwrap().key.display().to_string()
    );
    assert_eq!(project.path, main.display().to_string());
    assert_eq!(
        project.worktree,
        Some(Worktree {
            name: "app-feature".to_owned(),
            branch: Some("feature".to_owned()),
        })
    );
}

#[test]
fn a_folder_the_session_worked_in_resolving_sends_it_again() {
    let scratch = PathBuf::from("/scratch/session-1");
    let repo = PathBuf::from("/repos/app/src");
    let mut state =
        nakama_core::reducer::reduce(None, &worked_in("e1", 1_000, Some(&scratch), &scratch));
    state = nakama_core::reducer::reduce(Some(state), &worked_in("e2", 2_000, None, &repo));
    assert_eq!(Places::default().folders(&state), [scratch, repo.clone()]);

    let emitted = coalesce_messages(
        vec![
            Change::Committed(vec![state]),
            Change::Resolved(repo),
            Change::Resolved(PathBuf::from("/repos/unrelated")),
        ],
        INTERVAL * 2,
    );
    assert_eq!(
        emitted.len(),
        2,
        "sent, then sent again for the folder it worked in"
    );
}

#[test]
fn a_restart_puts_every_session_where_it_was() {
    // Live, a resume in the same project folder keeps the session on `app`. After a restart only
    // the resumed run's folders would count; the saved placement keeps it on `app`, even once
    // `app` is gone and every answer is new.
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("scratch/run-1");
    std::fs::create_dir_all(&first).unwrap();
    let app = repository(dir.path(), "repos/app");
    let database = dir.path().join("data/folders.db");
    let memory = || Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&first, &app]);
    let app_key = worktrees.get(&app).unwrap().key.display().to_string();
    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&first), &first),
        worked_in("e2", 2_000, None, &app),
        worked_in("e3", 3_000, Some(&first), &first),
    ] {
        let next = nakama_core::reducer::reduce(state.take(), &event);
        SessionSummary::resolved(&next, &places);
        state = Some(next);
    }
    let state = state.unwrap();
    let live = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(live.key, app_key);
    // Waits for the saves already sent.
    drop(places);

    let restarted = Places::remembering(Arc::clone(&worktrees), memory());
    let again = SessionSummary::resolved(&state, &restarted)
        .project
        .unwrap();
    assert_eq!(again, live, "the same card after a restart");
    drop(restarted);

    // The repository is gone, and the resolver starts from nothing.
    std::fs::remove_dir_all(&app).unwrap();
    let (fresh, _) = resolving();
    resolve_all(&fresh, &[&first]);
    let restarted = Places::remembering(fresh, memory());
    let after = SessionSummary::resolved(&state, &restarted)
        .project
        .unwrap();
    assert_eq!(
        after.key, app_key,
        "the saved card, whatever the folders say now"
    );
    assert_eq!(restarted.folders(&state), [first.clone(), app.clone()]);

    // A resume in another project folder replaces the saved placement.
    let second = dir.path().join("scratch/run-2");
    std::fs::create_dir_all(&second).unwrap();
    resolve_all(&restarted.worktrees, &[&second]);
    let resumed =
        nakama_core::reducer::reduce(Some(state), &worked_in("e4", 4_000, Some(&second), &second));
    let moved = SessionSummary::resolved(&resumed, &restarted)
        .project
        .unwrap();
    assert_eq!(moved.path, second.display().to_string());
    drop(restarted);
    assert!(
        memory().placements().is_empty(),
        "the old placement is dropped"
    );
}

/// Opens [`holds_new`]'s gate.
static NEW_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Resolves every folder at once, except those ending in `repos/new`, which wait for
/// [`NEW_GATE`].
fn holds_new(
    folder: &Path,
) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
    if folder.ends_with("repos/new") {
        while !*NEW_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    nakama_core::worktree::resolve_folder(folder)
}

#[test]
fn a_resume_whose_first_folder_resolves_later_is_sent_again() {
    // Run 1 joined `app`. A resume in another project folder, together with its first folder
    // `new`, arrives in one burst while `new` is not resolved yet: the session must be indexed
    // under `new` (not the old placement's `app`), so it is sent again once `new` resolves.
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("scratch/run-1");
    let second = dir.path().join("scratch/run-2");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let app = repository(dir.path(), "repos/app");
    let new = repository(dir.path(), "repos/new");
    let worktrees = Arc::new(Worktrees::start_with(holds_new, Duration::from_secs(60)));
    let (resolved_tx, resolved_rx) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = resolved_tx.send(folder.to_path_buf());
    });
    resolve_all(&worktrees, &[&first, &second, &app]);
    let places = Arc::new(Places::new(Arc::clone(&worktrees)));

    let mut state = None;
    let mut states = Vec::new();
    for event in [
        worked_in("e1", 1_000, Some(&first), &first),
        worked_in("e2", 2_000, None, &app),
        worked_in("e3", 3_000, Some(&second), &second),
        worked_in("e4", 4_000, None, &new),
    ] {
        let next = nakama_core::reducer::reduce(state.take(), &event);
        states.push(next.clone());
        state = Some(next);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_time()
        .build()
        .unwrap();
    let new_path = new.clone();
    let emitted: Vec<SessionsChanged> = runtime.block_on(async move {
        let (sender, receiver) = mpsc::unbounded_channel();
        let (out_tx, out_rx) = std_mpsc::channel();
        let summarize_places = Arc::clone(&places);
        let index_places = Arc::clone(&places);
        let task = tokio::spawn(coalesce::run(
            receiver,
            INTERVAL,
            move |state: &SessionState| Some(SessionSummary::resolved(state, &summarize_places)),
            move |state: &SessionState| index_places.folders(state),
            move |changed| out_tx.send(changed).unwrap(),
            |_| {},
        ));
        sender
            .send(Change::Committed(vec![states[1].clone()]))
            .unwrap();
        tokio::time::sleep(INTERVAL * 2).await;
        sender
            .send(Change::Committed(vec![
                states[2].clone(),
                states[3].clone(),
            ]))
            .unwrap();
        tokio::time::sleep(INTERVAL * 2).await;
        *NEW_GATE.lock().unwrap() = true;
        loop {
            let folder = resolved_rx.recv_timeout(RESOLVE_WAIT).unwrap();
            sender.send(Change::Resolved(folder.clone())).unwrap();
            if folder == new_path {
                break;
            }
        }
        tokio::time::sleep(INTERVAL * 2).await;
        drop(sender);
        task.await.unwrap();
        out_rx.try_iter().collect()
    });
    let cards: Vec<String> = emitted
        .iter()
        .flat_map(|changed| changed.sessions.iter())
        .map(|summary| summary.project.as_ref().unwrap().path.clone())
        .collect();
    // Run 1 on `app`, then the resume on its own folder until `new` resolves (sent again for
    // each folder that resolves meanwhile), and last on `new`.
    assert_eq!(cards.first(), Some(&app.display().to_string()), "{cards:?}");
    assert!(cards.contains(&second.display().to_string()), "{cards:?}");
    assert_eq!(
        cards.last(),
        Some(&new.display().to_string()),
        "never sent again once `new` resolved: {cards:?}"
    );
}

/// Opens [`hangs_on_stuck`]'s gate.
static STUCK_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Resolves every folder at once, except those ending in `stuck`, held until [`STUCK_GATE`]
/// opens: a folder on a mount that does not answer.
fn hangs_on_stuck(
    folder: &Path,
) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
    if folder.ends_with("stuck") {
        while !*STUCK_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    nakama_core::worktree::resolve_folder(folder)
}

#[test]
fn a_folder_on_a_stuck_mount_is_passed_over_in_time() {
    // The session first worked in `stuck`, then in `other`. `stuck` never answers: once it is
    // overdue, it is reported, and the session joins `other`.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let stuck = dir.path().join("volume/stuck");
    std::fs::create_dir_all(&stuck).unwrap();
    let other = repository(dir.path(), "repos/other");
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &stuck),
        worked_in("e3", 3_000, None, &other),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let worktrees = Arc::new(Worktrees::start_with(
        hangs_on_stuck,
        Duration::from_secs(60),
    ));
    worktrees.set_slow_after(Duration::from_millis(50));
    let (sender, changed) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    resolve_all(&worktrees, &[&scratch, &other]);
    let places = Places::new(Arc::clone(&worktrees));

    let waiting = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(
        waiting.path,
        scratch.display().to_string(),
        "waits for `stuck` at first"
    );
    while changed.recv_timeout(RESOLVE_WAIT).unwrap() != stuck {}
    let joined = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(joined.path, other.display().to_string());
    *STUCK_GATE.lock().unwrap() = true;
}

/// What the change task sent: changed summaries, or deleted sessions.
#[derive(Debug, PartialEq)]
enum Sent {
    Changed(Vec<String>),
    Removed(Vec<String>),
}

/// Runs the change task in virtual time over `changes`, `gap` apart, and returns what it sent, by
/// session id, in order.
fn coalesce_with_removals(changes: Vec<Change>, gap: Duration) -> Vec<Sent> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(async move {
        let (sender, receiver) = mpsc::unbounded_channel();
        let (out, emitted) = std_mpsc::channel();
        let out_removed = out.clone();
        let ids = |keys: &mut dyn Iterator<Item = &SessionKey>| -> Vec<String> {
            keys.map(|key| key.id.clone()).collect()
        };
        let task = tokio::spawn(coalesce::run(
            receiver,
            INTERVAL,
            |state: &SessionState| Some(SessionSummary::from(state)),
            |state: &SessionState| Places::default().folders(state),
            move |changed: SessionsChanged| {
                let keys = ids(&mut changed.sessions.iter().map(|summary| &summary.key));
                out.send(Sent::Changed(keys)).unwrap();
            },
            move |removed: SessionsRemoved| {
                out_removed
                    .send(Sent::Removed(ids(&mut removed.sessions.iter())))
                    .unwrap();
            },
        ));
        for change in changes {
            sender.send(change).unwrap();
            tokio::time::sleep(gap).await;
        }
        drop(sender);
        task.await.unwrap();
        emitted.try_iter().collect()
    })
}

#[test]
fn a_deleted_session_never_comes_back_through_the_change_events() {
    // Sessions 0 and 3 are in `/work/project-0`.
    let s0 = nakama_core::reducer::reduce(None, &scripted(0));
    let s3 = nakama_core::reducer::reduce(None, &scripted(3));
    let s0_again = nakama_core::reducer::reduce(None, &scripted(7));
    let sent = coalesce_with_removals(
        vec![
            Change::Committed(vec![s0.clone()]),
            // Pending when the delete arrives: dropped, never sent after it.
            Change::Committed(vec![s3.clone()]),
            Change::Removed(vec![key(3), key(0)]),
            // A list read before the delete, reported after it.
            Change::Seen(vec![s0, s3]),
            Change::Resolved(PathBuf::from("/work/project-0")),
        ],
        Duration::from_millis(1),
    );
    assert_eq!(
        sent,
        [
            Sent::Changed(vec!["s0".to_owned()]),
            Sent::Removed(vec!["s3".to_owned(), "s0".to_owned()]),
        ]
    );

    // An event after the delete starts the session anew.
    let sent = coalesce_with_removals(
        vec![
            Change::Removed(vec![key(0)]),
            Change::Committed(vec![s0_again]),
            Change::Resolved(PathBuf::from("/work/project-0")),
        ],
        INTERVAL * 2,
    );
    assert_eq!(
        sent,
        [
            Sent::Removed(vec!["s0".to_owned()]),
            Sent::Changed(vec!["s0".to_owned()]),
            Sent::Changed(vec!["s0".to_owned()]),
        ]
    );
}

/// A saved placement of a Desktop session started in `project` that joined `folder`'s
/// repository, as rows of [`PLACEMENT_FORMAT`] read.
fn joined_on(state: &SessionState, project: &Path, folder: &Path) -> String {
    let folder = folder.display().to_string();
    serde_json::to_string(&Joined {
        seen: state.last_event_key(),
        project_folder: project.display().to_string(),
        folder: folder.clone(),
        location: ProjectLocation {
            key: folder.clone(),
            path: folder,
            worktree: None,
        },
    })
    .unwrap()
}

fn saved(folder: &Path) -> nakama_core::worktree::Saved {
    nakama_core::worktree::Saved {
        key: folder.to_path_buf(),
        path: folder.to_path_buf(),
        worktree: None,
        branch: None,
    }
}

#[test]
fn retention_prunes_placements_and_folder_answers() {
    use nakama_core::worktree::Memory;

    let dir = TempDir::new().unwrap();
    // Session 0 started in a scratch folder and joined `app`; it is stored.
    let (events, scratch, app) = joined_app_events(dir.path());
    let state = nakama_core::reducer::replay(&events).unwrap();
    let path = stored(dir.path(), &events);
    let gone = dir.path().join("repos/gone");
    let memory = Arc::new(nakama_core::store::FolderMemory::at(
        dir.path().join("folders.db"),
    ));
    let json = |key: &SessionKey| serde_json::to_string(key).unwrap();
    memory.save_placement(&json(&key(0)), &joined_on(&state, &scratch, &app));
    // Sessions 5 and 6 are not stored; 6 was saved by a newer Nakama, so it is never loaded.
    memory.save_placement(&json(&key(5)), &joined_on(&state, &scratch, &gone));
    memory.save_placement(&json(&key(6)), r#"{"format":99,"anything":"new"}"#);
    memory.remember(&app, &saved(&app));
    memory.remember(&gone, &saved(&gone));

    let (worktrees, _) = resolving();
    let places = Arc::new(Places::remembering(worktrees, Arc::clone(&memory)));
    assert_eq!(places.joined().len(), 2);
    let reader = SessionReader::open_with(&path, places);
    async_runtime::block_on(reconcile(reader.clone()));

    // Sessions 5 and 6 go, and so does the folder only 5 named.
    assert_eq!(
        reader.places.joined().keys().cloned().collect::<Vec<_>>(),
        [key(0)]
    );
    // Waits for the placement writes already sent.
    drop(reader);
    let saved_placements: Vec<String> = memory
        .placements()
        .into_iter()
        .map(|(session, _)| session)
        .collect();
    assert_eq!(saved_placements, [json(&key(0))]);
    assert!(memory.recall(&app).is_some());
    assert!(memory.recall(&gone).is_none());
}

#[test]
fn deleted_sessions_are_forgotten_and_sent_to_the_ui() {
    let dir = TempDir::new().unwrap();
    let (events, scratch, app) = joined_app_events(dir.path());
    let state = nakama_core::reducer::replay(&events).unwrap();
    let path = stored(dir.path(), &events);
    let memory = Arc::new(nakama_core::store::FolderMemory::at(
        dir.path().join("folders.db"),
    ));
    let json = serde_json::to_string(&key(0)).unwrap();
    memory.save_placement(&json, &joined_on(&state, &scratch, &app));
    let (worktrees, _) = resolving();
    let places = Arc::new(Places::remembering(worktrees, Arc::clone(&memory)));
    assert_eq!(places.joined().len(), 1);
    let reader = SessionReader::open_with(&path, places);
    let (removed_tx, removed) = std_mpsc::channel();
    let (on_change, mut on_removed) = changes(
        &reader,
        |_| {},
        move |deleted| {
            let _ = removed_tx.send(deleted);
        },
    );

    // What the store thread does after retention deleted session 0.
    on_removed(vec![key(0)]);

    let sent = removed.recv_timeout(RESOLVE_WAIT).unwrap();
    assert_eq!(sent.sessions, [key(0)]);
    assert!(reader.places.joined().is_empty());
    drop((reader, on_change, on_removed));
    // The saver thread may still hold `memory` for a moment; the placement is gone either way.
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    while !memory.placements().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(memory.placements().is_empty());
}

#[test]
fn deleted_keys_are_bounded_and_keep_the_newest() {
    let mut deleted = DeletedKeys::default();
    let numbered = |n: usize| SessionKey {
        source: Source::ClaudeCode,
        id: format!("d{n}"),
    };
    for n in 0..DeletedKeys::CAP + 10 {
        deleted.insert(numbered(n));
    }
    assert_eq!(deleted.len(), DeletedKeys::CAP);
    assert!(!deleted.contains(&numbered(9)));
    assert!(deleted.contains(&numbered(10)));
    assert!(deleted.contains(&numbered(DeletedKeys::CAP + 9)));
    assert!(deleted.remove(&numbered(10)));
    assert!(!deleted.contains(&numbered(10)));
    assert_eq!(deleted.len(), DeletedKeys::CAP - 1);
}

#[test]
fn a_forgotten_session_is_not_placed_again_until_it_comes_back() {
    let dir = TempDir::new().unwrap();
    // Started in a scratch folder, it joins `app`: a placement that is saved.
    let (state, scratch, app) = joined_app(dir.path());
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let memory = Arc::new(nakama_core::store::FolderMemory::at(
        dir.path().join("folders.db"),
    ));
    let places = Places::remembering(worktrees, Arc::clone(&memory));

    // A summary built from a state read before the delete, after the delete.
    places.forget(std::slice::from_ref(state.key()));
    let shown = SessionSummary::resolved(&state, &places).project;
    assert!(shown.is_some(), "still shown where it would go");
    assert!(places.joined().is_empty(), "but not placed");

    // An event started it anew.
    places.revive([state.key()]);
    SessionSummary::resolved(&state, &places);
    assert_eq!(places.joined().len(), 1);
    drop(places);
    assert_eq!(memory.placements().len(), 1);
}

/// One thread forgets and revives a Desktop session while another places it: both take `joined`
/// and `forgotten`, so a lock-order mistake deadlocks at once. Fails rather than hangs.
#[test]
fn forgetting_while_placing_never_deadlocks() {
    let dir = TempDir::new().unwrap();
    let app = repository(dir.path(), "repos/app");
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&app]);
    let places = Arc::new(Places::new(worktrees));
    let state = nakama_core::reducer::reduce(None, &worked_in("e1", 1_000, Some(&app), &app));
    let run_for = Duration::from_secs(2);

    let (done, finished) = std_mpsc::channel();
    let forgetting = {
        let (places, key, done) = (Arc::clone(&places), state.key().clone(), done.clone());
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < run_for {
                places.forget(std::slice::from_ref(&key));
                places.revive([&key]);
            }
            done.send(()).unwrap();
        })
    };
    let placing = {
        let places = Arc::clone(&places);
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < run_for {
                SessionSummary::resolved(&state, &places);
            }
            done.send(()).unwrap();
        })
    };
    for _ in 0..2 {
        finished
            .recv_timeout(run_for + Duration::from_secs(20))
            .expect("a thread is stuck: Places took its locks in two orders");
    }
    forgetting.join().unwrap();
    placing.join().unwrap();
}

#[test]
fn a_new_commit_brings_a_deleted_session_back_to_its_card() {
    let dir = TempDir::new().unwrap();
    let app = repository(dir.path(), "repos/app");
    let event = worked_in("e1", 1_000, Some(&app), &app);
    let state = nakama_core::reducer::reduce(None, &event);
    let path = stored(dir.path(), &[event]);
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&app]);
    let places = Arc::new(Places::new(worktrees));
    let reader = SessionReader::open_with(&path, Arc::clone(&places));
    let (mut on_change, mut on_removed) = changes(&reader, |_| {}, |_| {});

    // What the store thread does: retention deletes it, then a new event starts it anew.
    on_removed(vec![state.key().clone()]);
    SessionSummary::resolved(&state, &places);
    assert!(places.joined().is_empty(), "not placed while deleted");
    on_change(vec![state.clone()]);
    assert!(
        places.joined().contains_key(state.key()),
        "placed again once committed"
    );
}

/// Opens [`hangs_on_dead`]'s gate.
static DEAD_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
/// How many folders [`hangs_on_dead`] has started on.
static DEAD_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Resolves every folder at once, except those named `dead-…`, held until [`DEAD_GATE`] opens:
/// folders on mounts that do not answer.
fn hangs_on_dead(
    folder: &Path,
) -> Result<nakama_core::worktree::Resolution, nakama_core::worktree::Unreadable> {
    let dead = folder
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("dead-"));
    if dead {
        DEAD_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        while !*DEAD_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    nakama_core::worktree::resolve_folder(folder)
}

#[test]
fn a_healthy_folder_queued_behind_stuck_mounts_is_waited_for_and_joined() {
    // Every resolver thread is held by a dead mount. The session first worked in `healthy`, which
    // is queued behind them, then in `other`, which is known. `healthy` was never looked at, so
    // the session waits on its own card, however long, and nothing is saved; once a thread frees
    // up, `healthy` is read and the session joins it, as a restart would place it.
    let dir = TempDir::new().unwrap();
    let scratch = dir.path().join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let healthy = repository(dir.path(), "repos/healthy");
    let other = repository(dir.path(), "repos/other");
    let dead: Vec<PathBuf> = (0..nakama_core::worktree::RESOLVER_THREADS)
        .map(|index| dir.path().join(format!("volume/dead-{index}")))
        .collect();
    for folder in &dead {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut state = None;
    for event in [
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &healthy),
        worked_in("e3", 3_000, None, &other),
    ] {
        state = Some(nakama_core::reducer::reduce(state, &event));
    }
    let state = state.unwrap();
    let slow_after = Duration::from_millis(50);
    let worktrees = Arc::new(Worktrees::start_with(
        hangs_on_dead,
        Duration::from_secs(60),
    ));
    worktrees.set_slow_after(slow_after);
    let (sender, changed) = std_mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    resolve_all(&worktrees, &[&scratch, &other]);
    while changed.try_recv().is_ok() {}
    for folder in &dead {
        assert_eq!(worktrees.get(folder), None);
    }
    let deadline = std::time::Instant::now() + RESOLVE_WAIT;
    while DEAD_CALLS.load(std::sync::atomic::Ordering::SeqCst) < dead.len() {
        assert!(
            std::time::Instant::now() < deadline,
            "the threads were never held"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let database = dir.path().join("data/folders.db");
    let memory = Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let places = Places::remembering(Arc::clone(&worktrees), memory);

    let queued_at = std::time::Instant::now();
    let waiting = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(waiting.path, scratch.display().to_string());
    // The dead mounts are reported while they hold every thread; `healthy` is not.
    let mut reported = HashSet::new();
    while reported.len() < dead.len() {
        let folder = changed
            .recv_timeout(RESOLVE_WAIT)
            .expect("reported in time");
        assert!(dead.contains(&folder), "{folder:?} was reported");
        reported.insert(folder);
    }
    std::thread::sleep((slow_after * 4).saturating_sub(queued_at.elapsed()));
    assert_eq!(
        worktrees.look(&healthy),
        nakama_core::worktree::Look::Pending,
        "a queued folder is not looked at yet, so it is not unreadable"
    );
    let still = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(
        still.path,
        scratch.display().to_string(),
        "never joins `other`"
    );
    assert!(places.flush(RESOLVE_WAIT));
    assert!(
        nakama_core::store::FolderMemory::at(database.clone())
            .placements()
            .is_empty(),
        "nothing saved while it waits"
    );

    *DEAD_GATE.lock().unwrap() = true;
    // On a loaded machine the read itself may outlast `slow_after`, and be reported overdue
    // first: wait for its answer.
    while !matches!(
        worktrees.look(&healthy),
        nakama_core::worktree::Look::Answer(_)
    ) {
        changed
            .recv_timeout(RESOLVE_WAIT)
            .expect("`healthy` was never read");
    }
    let joined = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(joined.path, healthy.display().to_string());
    assert!(places.flush(RESOLVE_WAIT));
    let saved = nakama_core::store::FolderMemory::at(database).placements();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].1.contains("repos/healthy"), "{saved:?}");
}

/// A Desktop session that worked in `<dir>/scratch/session-1` and then in `<dir>/repos/app`.
fn joined_app(dir: &Path) -> (SessionState, PathBuf, PathBuf) {
    let (events, scratch, app) = joined_app_events(dir);
    let state = nakama_core::reducer::replay(&events).unwrap();
    (state, scratch, app)
}

/// [`joined_app`]'s events, to store them.
fn joined_app_events(dir: &Path) -> (Vec<SessionEvent>, PathBuf, PathBuf) {
    let scratch = dir.join("scratch/session-1");
    std::fs::create_dir_all(&scratch).unwrap();
    let app = repository(dir, "repos/app");
    let events = vec![
        worked_in("e1", 1_000, Some(&scratch), &scratch),
        worked_in("e2", 2_000, None, &app),
    ];
    (events, scratch, app)
}

#[test]
fn placement_rows_keep_their_shape() {
    // Fails when the JSON a placement is saved in changes: bump `PLACEMENT_FORMAT`, and teach
    // `loaded` the old format (or drop it on purpose), before changing the expected text.
    let state =
        nakama_core::reducer::reduce(None, &worked_in("e1", 1_000, None, Path::new("/work/app")));
    let joined = Joined {
        seen: state.last_event_key(),
        project_folder: "/scratch/session-1".to_owned(),
        folder: "/work/app-feature".to_owned(),
        location: ProjectLocation {
            key: "/work/app".to_owned(),
            path: "/work/app".to_owned(),
            worktree: Some(Worktree {
                name: "app-feature".to_owned(),
                branch: Some("feature".to_owned()),
            }),
        },
    };
    let saved = serde_json::to_string(&SavedPlacement {
        format: PLACEMENT_FORMAT,
        joined: &joined,
    })
    .unwrap();
    assert_eq!(
        saved,
        r#"{"format":1,"seen":{"timestamp":1000,"precedence":3},"project_folder":"/scratch/session-1","folder":"/work/app-feature","location":{"key":"/work/app","path":"/work/app","worktree":{"name":"app-feature","branch":"feature"}}}"#
    );
}

#[test]
fn saved_placement_rows_of_other_formats_are_handled_deliberately() {
    let dir = TempDir::new().unwrap();
    let (state, scratch, app) = joined_app(dir.path());
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let database = dir.path().join("data/folders.db");
    let memory = || Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let session = serde_json::to_string(state.key()).unwrap();
    let other = |id: &str| {
        serde_json::to_string(&SessionKey {
            source: Source::ClaudeCode,
            id: id.to_owned(),
        })
        .unwrap()
    };
    // A row as saved before placements had a format: its card is used, whatever the folders say.
    let saved_before_formats = serde_json::json!({
        "seen": { "timestamp": 1_000, "precedence": 0 },
        "project_folder": scratch.display().to_string(),
        "folder": "/elsewhere/feature",
        "location": {
            "key": "/elsewhere/main",
            "path": "/elsewhere/main",
            "worktree": { "name": "feature", "branch": null },
        },
    });
    let rows = memory();
    rows.save_placement(&session, &saved_before_formats.to_string());
    // A newer Nakama's row: left as it is, not used.
    let newer = r#"{"format":99,"anything":"else"}"#;
    rows.save_placement(&other("newer"), newer);
    // An unknown older format, and a row that does not parse: dropped.
    rows.save_placement(&other("older"), r#"{"format":0,"seen":1}"#);
    // A row placing a session by its own project folder, as earlier builds saved: dropped.
    let own_folder = serde_json::json!({
        "format": 1,
        "seen": { "timestamp": 1_000, "precedence": 0 },
        "project_folder": "/work/own",
        "folder": "/work/own",
        "location": { "key": "/work/own", "path": "/work/own", "worktree": null },
    });
    rows.save_placement(&other("own"), &own_folder.to_string());
    rows.save_placement(&other("broken"), r#"{"format":1,"folder":3}"#);
    rows.save_placement(&other("garbage"), "not json");
    drop(rows);

    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let shown = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(shown.key, "/elsewhere/main", "the saved card, not `app`");
    assert_eq!(
        shown.worktree.map(|worktree| worktree.name).as_deref(),
        Some("feature")
    );
    assert_eq!(places.joined().len(), 1, "only the readable row is used");
    assert!(places.flush(RESOLVE_WAIT));
    let mut left: Vec<(String, String)> = memory().placements();
    left.sort();
    let mut expected = vec![
        (other("newer"), newer.to_owned()),
        (session, saved_before_formats.to_string()),
    ];
    expected.sort();
    assert_eq!(left, expected);
}

#[test]
fn placements_queued_at_exit_are_on_disk_after_the_flush() {
    let dir = TempDir::new().unwrap();
    let (state, scratch, app) = joined_app(dir.path());
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let database = dir.path().join("data/folders.db");
    let sessions_db = dir.path().join("data/nakama.db");
    drop(Store::open(&sessions_db).unwrap());
    let memory = Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let reader = SessionReader::open_with(
        &sessions_db,
        Arc::new(Places::remembering(Arc::clone(&worktrees), memory)),
    );
    let card = SessionSummary::resolved(&state, &reader.places)
        .project
        .unwrap();
    assert_eq!(card.path, app.display().to_string());
    // What the app does on its exit event, the reader still alive.
    assert!(reader.finish(SAVE_WAIT_AT_EXIT));
    let saved = nakama_core::store::FolderMemory::at(database).placements();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0].0, serde_json::to_string(state.key()).unwrap());
    let row: serde_json::Value = serde_json::from_str(&saved[0].1).unwrap();
    assert_eq!(
        row["format"], PLACEMENT_FORMAT,
        "saved with its format: {row}"
    );
}

#[test]
fn finishing_waits_for_the_change_events_to_emit_what_is_left() {
    let dir = TempDir::new().unwrap();
    let (events, scratch, app) = joined_app_events(dir.path());
    let state = nakama_core::reducer::replay(&events).unwrap();
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let sessions_db = dir.path().join("data/nakama.db");
    // Stored, as the ingest server would have: the startup reconcile keeps its placement.
    Store::open(&sessions_db)
        .unwrap()
        .append_all(&events)
        .unwrap();
    let database = dir.path().join("data/folders.db");
    let memory = Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let reader = SessionReader::open_with(
        &sessions_db,
        Arc::new(Places::remembering(Arc::clone(&worktrees), memory)),
    );
    let (emitted, received) = std_mpsc::channel();
    let (mut on_change, on_removed) = changes(
        &reader,
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );
    on_change(vec![state.clone()]);
    // The ingest server still runs (its callbacks are alive): the change events have not ended.
    assert!(!reader.finish(Duration::from_millis(50)));

    // It stops: the change events emit what is left and end, and only then is it finished.
    drop((on_change, on_removed));
    assert!(reader.finish(SAVE_WAIT_AT_EXIT));
    let sent: Vec<SessionsChanged> = received.try_iter().collect();
    assert!(
        sent.iter()
            .flat_map(|changed| &changed.sessions)
            .any(|summary| summary.key == *state.key()),
        "emitted before `finish` returned"
    );
    assert_eq!(
        nakama_core::store::FolderMemory::at(database)
            .placements()
            .len(),
        1
    );
}

/// Opens [`StuckRows`]' gate.
static ROWS_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Placement rows on a disk that does not answer until [`ROWS_GATE`] opens.
#[derive(Default)]
struct StuckRows {
    saved: std::sync::Mutex<Vec<String>>,
}

impl PlacementRows for StuckRows {
    fn placements(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    fn save_placement(&self, session: &str, _: &str) {
        while !*ROWS_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.saved.lock().unwrap().push(session.to_owned());
    }

    fn forget_placement(&self, _: &str) {}
}

#[test]
fn the_flush_at_exit_gives_up_after_its_wait_when_the_disk_does_not_answer() {
    let dir = TempDir::new().unwrap();
    let (state, scratch, app) = joined_app(dir.path());
    let (worktrees, _) = resolving();
    resolve_all(&worktrees, &[&scratch, &app]);
    let rows = Arc::new(StuckRows::default());
    let places = Places::with_rows(Arc::clone(&worktrees), Arc::clone(&rows) as _, None);
    let card = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(card.path, app.display().to_string(), "placing never waits");

    let started = std::time::Instant::now();
    let flushed = places.flush(Duration::from_millis(50));
    let waited = started.elapsed();
    let saved_meanwhile = rows.saved.lock().unwrap().len();
    // Opened before any assertion, so a failure never leaves the saver held (dropping `places`
    // waits for it).
    *ROWS_GATE.lock().unwrap() = true;
    assert!(!flushed, "not saved yet");
    assert!(waited < RESOLVE_WAIT, "the wait is bounded");
    assert_eq!(saved_meanwhile, 0);

    assert!(places.flush(RESOLVE_WAIT));
    assert_eq!(rows.saved.lock().unwrap().len(), 1);
}

#[test]
fn only_placements_that_took_another_folders_place_are_saved() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("data/folders.db");
    let memory = || Arc::new(nakama_core::store::FolderMemory::at(database.clone()));
    let (worktrees, _) = resolving();

    // A project folder that is a repository places its session by itself: no row.
    let repo = repository(dir.path(), "repos/own");
    let own = nakama_core::reducer::reduce(None, &worked_in("e1", 1_000, Some(&repo), &repo));
    resolve_all(&worktrees, &[&repo]);
    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let card = SessionSummary::resolved(&own, &places).project.unwrap();
    assert_eq!(card.path, repo.display().to_string());
    assert!(places.joined().contains_key(own.key()), "held in memory");
    assert!(places.flush(RESOLVE_WAIT));
    assert!(memory().placements().is_empty(), "no row for it");
    drop(places);

    // A session that joined another folder is saved, and stays saved when it is found nested
    // (nested sessions are placed like any other, spec question Q83).
    let (mut state, scratch, app) = joined_app(dir.path());
    resolve_all(&worktrees, &[&scratch, &app]);
    let places = Places::remembering(Arc::clone(&worktrees), memory());
    let card = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(card.path, app.display().to_string());
    assert!(places.flush(RESOLVE_WAIT));
    assert_eq!(memory().placements().len(), 1);

    state.set_host_link(nakama_core::reducer::HostLink {
        nested: true,
        parent: None,
    });
    let nested = SessionSummary::resolved(&state, &places).project.unwrap();
    assert_eq!(nested.path, app.display().to_string());
    assert!(places.flush(RESOLVE_WAIT));
    assert_eq!(memory().placements().len(), 1, "its row is kept");
    let _ = scratch;
}

mod ignore;

/// Unread (ING-8, PRD 03 FR-18b) end to end: a turn that finished with a message reaches the UI
/// Unread, and `mark_session_read` clears it through the ingest server's store thread.
#[test]
fn marking_a_session_read_reaches_the_ui() {
    let dir = TempDir::new().unwrap();
    let config = IngestConfig::new(dir.path().join("nakama.sock"), dir.path().join("nakama.db"));
    let ingest::Startup::Bound(server) = ingest::bind(Some(config.clone())) else {
        panic!("bind failed");
    };
    let (emitted, received) = std_mpsc::channel();
    let (on_change, on_removed) = changes(
        &SessionReader::unavailable(),
        move |changed| {
            let _ = emitted.send(changed);
        },
        |_| {},
    );
    let app = mock_app();
    app.manage(SeenSessions::new(server.seen_writer()));
    let running = ingest::start(server, on_change, on_removed);
    let next = |unread: bool| loop {
        let changed = received
            .recv_timeout(ARRIVAL_LIMIT)
            .expect("the session never arrived");
        if let Some(summary) = changed.sessions.into_iter().find(|s| s.key == key(0))
            && summary.unread == unread
        {
            return summary;
        }
    };

    let event = |index: u64, body| SessionEvent {
        id: format!("read-{index}"),
        timestamp: Timestamp::from_micros(index * 1_000),
        body,
        ..scripted(0)
    };
    let send = |events: [SessionEvent; 2]| {
        let mut stream = UnixStream::connect(&config.socket_path).unwrap();
        for event in events {
            stream
                .write_all(&encode_batch(&Batch::from(event)).unwrap())
                .unwrap();
        }
    };
    let finished = |index: u64| {
        event(
            index,
            EventBody::TurnFinished(TurnFinished {
                last_message_preview: Some("Done.".to_owned()),
                ..TurnFinished::default()
            }),
        )
    };
    let read = |through: Option<u64>| {
        async_runtime::block_on(mark_session_read(
            app.state(),
            key(0),
            through.map(Timestamp::from_micros),
        ))
    };

    send([
        event(1, EventBody::TurnStarted(TurnStarted::default())),
        finished(2),
    ]);
    let unread = next(true);
    assert_eq!(unread.status, SessionStatus::Idle);
    assert_eq!(unread.last_message_at, Some(Timestamp::from_micros(2_000)));

    // Read through an older message: still Unread (and nothing is sent for it).
    read(Some(1_500)).unwrap();
    read(Some(2_000)).unwrap();
    let shown = next(false);
    assert_eq!(shown.last_message_at, Some(Timestamp::from_micros(2_000)));

    // A newer message arrives before the UI shows it: reading through the one it showed leaves
    // the newer one Unread.
    send([
        event(3, EventBody::TurnStarted(TurnStarted::default())),
        finished(4),
    ]);
    let newer = next(true);
    assert_eq!(newer.last_message_at, Some(Timestamp::from_micros(4_000)));
    read(Some(2_000)).unwrap();
    // No message shown: nothing to mark.
    read(None).unwrap();
    read(Some(4_000)).unwrap();
    assert_eq!(
        next(false).last_message_at,
        Some(Timestamp::from_micros(4_000))
    );
    // An unknown session changes nothing.
    async_runtime::block_on(mark_session_read(
        app.state(),
        key(99),
        Some(Timestamp::from_micros(4_000)),
    ))
    .unwrap();
    running.stop();

    // The server has stopped: there is nowhere to record it.
    assert_eq!(read(Some(5_000)), Err(SessionsError::Unavailable));
    let stored = Store::open(&config.database_path)
        .unwrap()
        .session(&key(0))
        .unwrap()
        .unwrap();
    assert!(!stored.unread());
    assert_eq!(stored.seen_at(), Some(Timestamp::from_micros(4_000)));
}

#[test]
fn marking_read_without_a_database_is_unavailable() {
    let app = mock_app();
    app.manage(SeenSessions::unavailable());
    assert_eq!(
        async_runtime::block_on(mark_session_read(
            app.state(),
            key(0),
            Some(Timestamp::from_micros(1))
        )),
        Err(SessionsError::Unavailable)
    );
}

/// A message dated ahead of now by its producer is not read early: the session counts as seen
/// no later than now.
#[test]
fn reading_through_a_message_never_counts_past_now() {
    let (early, late) = (Timestamp::from_micros(10), Timestamp::from_micros(20));
    assert_eq!(seen_through(early, late), early);
    assert_eq!(seen_through(late, early), early);
}
