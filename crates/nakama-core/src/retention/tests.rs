//! Retention and staleness tests: every rule with a fake clock, rebuilds after deletion, the
//! bounded vacuum, ingest running alongside a pass, and the server's schedule. Every database is
//! in a temporary directory.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nakama_schema::{
    AttentionRequested, ChildSession, EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded,
    SessionEvent, SessionKey, SessionStarted, Source, Timestamp, ToolFinished, ToolOutcome,
    TurnFinished, TurnStarted,
};
use rusqlite::Connection;
use tempfile::TempDir;

use super::{PassReport, RetentionConfig, STALE_REASON, Writer, is_stale, run_pass, synthetic_end};
use crate::ingest::{IngestConfig, IngestServer};
use crate::liveness::watchable;
use crate::reducer::{OrderKey, SessionState, Status, reduce};
use crate::store::Store;

const DAY_US: u64 = 24 * 60 * 60 * 1_000_000;
const HOUR_US: u64 = 60 * 60 * 1_000_000;
/// A PID an agent process could have: liveness watches sessions with it, so staleness leaves
/// them alone.
const PID: u32 = 4242;
/// The fake clock's reading: day 100.
const NOW: u64 = 100 * DAY_US;

fn now() -> Timestamp {
    Timestamp::from_micros(NOW)
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

/// An event of session `session` at `at` microseconds, from a process with `pid`.
fn event(session: &str, id: &str, at: u64, pid: Option<u32>, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(at),
        session: key(session),
        tool: ReportingTool::ClaudeCode,
        pid,
        cwd: Some("/work/app/src".to_owned()),
        project_dir: Some("/work/app".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn started(session: &str, id: &str, at: u64, pid: Option<u32>) -> SessionEvent {
    event(
        session,
        id,
        at,
        pid,
        EventBody::SessionStarted(SessionStarted {
            title: Some("Fix the parser".to_owned()),
            source: Some("startup".to_owned()),
            transcript_path: Some(format!("/transcripts/{session}.jsonl")),
            permission_mode: None,
            effort: None,
        }),
    )
}

fn prompt(session: &str, id: &str, at: u64, pid: Option<u32>) -> SessionEvent {
    event(
        session,
        id,
        at,
        pid,
        EventBody::TurnStarted(TurnStarted::default()),
    )
}

fn finished(session: &str, id: &str, at: u64, pid: Option<u32>) -> SessionEvent {
    event(
        session,
        id,
        at,
        pid,
        EventBody::TurnFinished(TurnFinished::default()),
    )
}

fn ended(session: &str, id: &str, at: u64) -> SessionEvent {
    event(
        session,
        id,
        at,
        Some(4242),
        EventBody::SessionEnded(SessionEnded {
            reason: Some("logout".to_owned()),
        }),
    )
}

fn permission(session: &str, id: &str, at: u64) -> SessionEvent {
    event(
        session,
        id,
        at,
        None,
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: serde_json::from_value(serde_json::json!({
                "type": "permission",
                "tool_name": "Bash",
            }))
            .unwrap(),
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }),
    )
}

/// A database file with two connections to it: the one ingest writes through, and the one a
/// pass reads and bulk deletes through.
struct Db {
    _dir: TempDir,
    path: PathBuf,
    writer: Store,
    pass: Store,
}

impl Db {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nakama.db");
        let writer = Store::open(&path).unwrap();
        let pass = Store::open(&path).unwrap();
        Self {
            _dir: dir,
            path,
            writer,
            pass,
        }
    }

    /// Stores `events` one by one, each as it happens: the clock reads its own time.
    fn append(&mut self, events: &[SessionEvent]) {
        for event in events {
            self.append_at(event.timestamp.as_micros(), std::slice::from_ref(event));
        }
    }

    /// Stores `events` at `at` microseconds.
    fn append_at(&mut self, at: u64, events: &[SessionEvent]) {
        self.writer
            .set_clock(Arc::new(move || Timestamp::from_micros(at)));
        self.writer.append_all(events).unwrap();
    }

    fn run(&mut self, config: &RetentionConfig) -> PassReport {
        self.run_at(NOW, config)
    }

    fn run_at(&mut self, at: u64, config: &RetentionConfig) -> PassReport {
        self.writer
            .set_clock(Arc::new(move || Timestamp::from_micros(at)));
        let now = Timestamp::from_micros(at);
        run_pass(
            &mut self.pass,
            &mut self.writer,
            config,
            now,
            &watchable,
            &|| false,
        )
        .unwrap()
    }

    fn session(&self, id: &str) -> Option<SessionState> {
        self.writer.session(&key(id)).unwrap()
    }

    fn event_ids(&self, id: &str) -> Vec<String> {
        self.writer
            .events(&key(id))
            .unwrap()
            .into_iter()
            .map(|event| event.id)
            .collect()
    }

    fn count(&self, sql: &str) -> i64 {
        Connection::open(&self.path)
            .unwrap()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }
}

/// The defaults, with no pause between batches.
fn config() -> RetentionConfig {
    RetentionConfig {
        pause: Duration::ZERO,
        ..RetentionConfig::default()
    }
}

fn text(fact: Option<&String>) -> Option<&str> {
    fact.map(String::as_str)
}

#[test]
fn the_defaults_follow_the_spec() {
    let config = RetentionConfig::default();
    assert_eq!(config.events, Duration::from_hours(168));
    assert_eq!(config.ended_sessions, Duration::from_hours(168));
    assert!(config.batch > 0 && config.vacuum_pages > 0 && config.vacuum_steps > 0);
}

#[test]
fn events_are_kept_seven_days_by_age() {
    let mut db = Db::new();
    let window = NOW - 7 * DAY_US;
    db.append(&[
        started("s1", "old", window - 1, Some(PID)),
        prompt("s1", "edge", window, Some(PID)),
        finished("s1", "new", NOW - HOUR_US, Some(PID)),
    ]);

    let report = db.run(&config());

    assert_eq!(report.deleted_events, 1);
    assert_eq!(db.event_ids("s1"), ["edge", "new"]);
    // The session itself stays, with what the deleted event set.
    let state = db.session("s1").unwrap();
    assert_eq!(text(state.facts().title.get()), Some("Fix the parser"));
    assert_eq!(state.first_event_at(), Timestamp::from_micros(window - 1));
    // A second pass finds nothing more.
    assert_eq!(db.run(&config()).deleted_events, 0);
}

#[test]
fn the_event_window_is_configurable() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 3 * DAY_US, Some(PID)),
        prompt("s1", "b", NOW - DAY_US, Some(PID)),
    ]);
    let config = RetentionConfig {
        events: Duration::from_hours(48),
        ..config()
    };
    assert_eq!(db.run(&config).deleted_events, 1);
    assert_eq!(db.event_ids("s1"), ["b"]);
}

#[test]
fn events_are_deleted_in_batches() {
    let mut db = Db::new();
    let events: Vec<_> = (0..25)
        .map(|n| prompt("s1", &format!("e{n}"), DAY_US + n, Some(PID)))
        .collect();
    db.append(&events);
    assert_eq!(db.pass.delete_events_before(now(), 10).unwrap(), 10);
    assert_eq!(db.event_ids("s1").len(), 15);

    let report = db.run(&RetentionConfig {
        batch: 10,
        ..config()
    });
    assert_eq!(report.deleted_events, 15);
    assert!(db.event_ids("s1").is_empty());
}

#[test]
fn a_rebuild_after_deletion_keeps_facts_and_recent_status() {
    let mut db = Db::new();
    let mut desktop = started("working", "w1", NOW - 10 * DAY_US, Some(7));
    desktop.host_session_id = Some("host-1".to_owned());
    desktop.host_title = Some("Desktop title".to_owned());
    desktop.inbox_socket = Some("/run/nakama/inbox-working.sock".to_owned());
    // A first prompt, in another folder of the run.
    let mut early = event(
        "working",
        "w1b",
        NOW - 10 * DAY_US + 1,
        Some(7),
        EventBody::TurnStarted(TurnStarted {
            prompt_preview: Some("Fix the parser".to_owned()),
            ..TurnStarted::default()
        }),
    );
    early.cwd = Some("/work/lib".to_owned());
    db.append(&[
        // Started ten days ago; its latest turn began an hour ago.
        desktop,
        early,
        finished("working", "w2", NOW - 9 * DAY_US, Some(7)),
        prompt("working", "w3", NOW - HOUR_US, Some(7)),
        // Silent for longer than the window, its process still alive.
        started("silent", "s1", NOW - 12 * DAY_US, Some(8)),
        prompt("silent", "s2", NOW - 11 * DAY_US, Some(8)),
        // Every event within the window.
        started("recent", "r1", NOW - 2 * DAY_US, Some(9)),
        prompt("recent", "r2", NOW - DAY_US, Some(9)),
        finished("recent", "r3", NOW - HOUR_US, Some(9)),
    ]);
    let before = db.writer.sessions().unwrap();
    assert_eq!(db.session("silent").unwrap().status(), Status::Working);
    let folders = |state: &SessionState| -> (Vec<String>, Vec<String>) {
        let mut all: Vec<String> = state.facts().cwds.iter().cloned().collect();
        all.sort();
        (all, state.facts().cwds.in_run().cloned().collect())
    };
    let working_folders = folders(&db.session("working").unwrap());
    assert_eq!(working_folders.1, ["/work/app/src", "/work/lib"]);

    let report = db.run(&config());
    assert_eq!(report.deleted_events, 5);
    db.writer.rebuild().unwrap();

    // All its events kept: exactly as stored (FR-6).
    let recent = before.iter().find(|state| state.key() == &key("recent"));
    assert_eq!(db.session("recent").as_ref(), recent);

    // Active within the window: its facts and its status.
    let working = db.session("working").unwrap();
    assert_eq!(working.status(), Status::Working);
    assert_eq!(working.title(), Some("Fix the parser"));
    let facts = working.facts();
    assert_eq!(text(facts.project_dir.get()), Some("/work/app"));
    assert_eq!(text(facts.start_cwd.get()), Some("/work/app/src"));
    assert_eq!(text(facts.cwd.get()), Some("/work/app/src"));
    assert_eq!(
        text(facts.transcript_path.get()),
        Some("/transcripts/working.jsonl")
    );
    assert_eq!(working.host_session_id(), Some("host-1"));
    assert_eq!(text(facts.host_title.get()), Some("Desktop title"));
    assert_eq!(facts.pid.get(), Some(&7));
    assert_eq!(
        working.first_event_at(),
        Timestamp::from_micros(NOW - 10 * DAY_US)
    );
    assert_eq!(working.start_source(), Some("startup"));
    // What places it on Home and what Home shows without a title.
    assert_eq!(folders(&working), working_folders);
    assert_eq!(
        text(facts.inbox_socket.get()),
        Some("/run/nakama/inbox-working.sock")
    );
    assert_eq!(
        text(facts.last_prompt_preview.get()),
        Some("Fix the parser")
    );

    // Silent for longer: its facts, and Idle until its next event (Q32).
    let silent = db.session("silent").unwrap();
    assert_eq!(silent.status(), Status::Idle);
    assert_eq!(silent.title(), Some("Fix the parser"));
    assert_eq!(
        silent.last_event_at(),
        Timestamp::from_micros(NOW - 11 * DAY_US)
    );

    // Replay agrees with what the rebuild stored, and a second rebuild changes nothing.
    assert_eq!(db.writer.replay().unwrap(), db.writer.sessions().unwrap());
    let rebuilt = db.writer.sessions().unwrap();
    db.writer.rebuild().unwrap();
    assert_eq!(db.writer.sessions().unwrap(), rebuilt);

    // A newer `session.started` still moves the sticky facts (a resume elsewhere).
    let mut resumed = started("working", "w4", NOW, Some(11));
    resumed.project_dir = Some("/work/other".to_owned());
    db.append(&[resumed]);
    let working = db.session("working").unwrap();
    assert_eq!(text(working.facts().project_dir.get()), Some("/work/other"));
}

#[test]
fn a_child_keeps_its_parent_after_both_were_trimmed() {
    let mut db = Db::new();
    let mut starting_call = event(
        "parent",
        "p2",
        NOW - 9 * DAY_US,
        Some(PID),
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("call-1".to_owned()),
            tool_name: "start_session".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: Some(ChildSession {
                host_session_id: "host-child".to_owned(),
                title: Some("Child task".to_owned()),
            }),
            ..Default::default()
        }),
    );
    starting_call.host_session_id = Some("host-parent".to_owned());
    let mut child_start = started("child", "c1", NOW - 9 * DAY_US + 10, Some(2));
    child_start.host_session_id = Some("host-child".to_owned());
    let mut child_prompt = prompt("child", "c2", NOW - HOUR_US, Some(2));
    child_prompt.host_session_id = Some("host-child".to_owned());
    db.append(&[
        started("parent", "p1", NOW - 10 * DAY_US, Some(PID)),
        starting_call,
        child_start,
        child_prompt,
    ]);
    assert_eq!(db.session("child").unwrap().parent(), Some(&key("parent")));

    db.run(&config());
    db.writer.rebuild().unwrap();

    let child = db.session("child").unwrap();
    assert_eq!(child.parent(), Some(&key("parent")));
    assert!(!child.facts().host_link.nested);
    assert_eq!(child.status(), Status::Working);
}

#[test]
fn ended_sessions_are_deleted_seven_days_after_ending() {
    let mut db = Db::new();
    let window = NOW - 7 * DAY_US;
    let mut gone = started("gone", "g1", window - 3 * DAY_US, Some(PID));
    gone.host_session_id = Some("host-gone".to_owned());
    db.append(&[
        gone,
        ended("gone", "g2", window - 1),
        started("kept", "k1", window - DAY_US, Some(2)),
        ended("kept", "k2", window),
        started("open", "o1", window - 3 * DAY_US, Some(3)),
    ]);
    assert_eq!(db.count("SELECT COUNT(*) FROM session_hosts"), 1);

    let report = db.run(&config());

    assert_eq!(report.deleted_sessions, [key("gone")]);
    assert_eq!(db.session("gone"), None);
    assert!(db.event_ids("gone").is_empty());
    assert_eq!(db.count("SELECT COUNT(*) FROM session_hosts"), 0);
    assert_eq!(db.session("kept").unwrap().status(), Status::Ended);
    // Only its old start went, by age: the end is within the window.
    assert_eq!(db.event_ids("kept"), ["k2"]);
    assert!(db.session("open").is_some());
    // Never brought back by a rebuild.
    db.writer.rebuild().unwrap();
    assert_eq!(db.session("gone"), None);
    assert_eq!(db.session("kept").unwrap().status(), Status::Ended);
}

#[test]
fn ended_sessions_go_with_all_their_events_in_batches() {
    let mut db = Db::new();
    // Events kept 30 days: every event of the ended sessions is still there.
    let config = RetentionConfig {
        events: Duration::from_hours(720),
        batch: 3,
        ..config()
    };
    let mut events = vec![started("gone", "g0", NOW - 9 * DAY_US, Some(PID))];
    events
        .extend((1..10).map(|n| prompt("gone", &format!("g{n}"), NOW - 9 * DAY_US + n, Some(PID))));
    events.push(ended("gone", "end", NOW - 8 * DAY_US));
    for n in 0..4 {
        let id = format!("other-{n}");
        events.push(started(&id, &format!("{id}-a"), NOW - 9 * DAY_US, Some(2)));
        events.push(ended(&id, &format!("{id}-b"), NOW - 8 * DAY_US));
    }
    db.append(&events);

    let report = db.run(&config);

    assert_eq!(report.deleted_sessions.len(), 5);
    assert_eq!(report.deleted_events, 19);
    assert_eq!(db.count("SELECT COUNT(*) FROM events"), 0);
    assert_eq!(db.count("SELECT COUNT(*) FROM sessions"), 0);
}

#[test]
fn a_session_resumed_after_it_was_picked_is_not_deleted() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 10 * DAY_US, Some(PID)),
        ended("s1", "b", NOW - 9 * DAY_US),
    ]);
    let cutoff = Timestamp::from_micros(NOW - 7 * DAY_US);
    let picked = db.pass.ended_before(cutoff, 10).unwrap();
    assert_eq!(picked, [key("s1")]);
    // Resumed before the delete reaches the writer.
    db.append(&[started("s1", "c", NOW, Some(2))]);
    assert!(db.writer.delete_ended(picked, cutoff).unwrap().is_empty());
    assert_eq!(db.session("s1").unwrap().status(), Status::Idle);
}

#[test]
fn staleness_covers_a_session_liveness_could_not_watch() {
    let mut db = Db::new();
    db.append(&[prompt("s1", "a", NOW - 2 * DAY_US, Some(PID))]);
    let pass = |db: &mut Db, watched: &dyn Fn(&SessionState) -> bool| {
        run_pass(
            &mut db.pass,
            &mut db.writer,
            &config(),
            now(),
            watched,
            &|| false,
        )
        .unwrap()
    };
    // Watched: liveness ends it when its process exits.
    assert_eq!(pass(&mut db, &watchable).ended_stale, 0);
    // Not watched (past the cap, or the watch failed): stale, as if it had no PID.
    assert_eq!(pass(&mut db, &|_| false).ended_stale, 1);
}

#[test]
fn staleness_ends_sessions_with_no_pid_after_the_period() {
    let after = Duration::from_hours(24);
    let at = Timestamp::from_micros;
    let working = reduce(None, &prompt("s1", "a", NOW - DAY_US, None));
    assert_eq!(working.status(), Status::Working);
    assert!(is_stale(&working, now(), after));
    assert!(
        !is_stale(&working, at(NOW - 1), after),
        "one microsecond short"
    );

    let needs_you = reduce(None, &permission("s2", "b", NOW - 2 * DAY_US));
    assert_eq!(needs_you.status(), Status::NeedsYou);
    assert!(is_stale(&needs_you, now(), after));

    let idle = reduce(None, &finished("s5", "e", NOW - 2 * DAY_US, None));
    assert_eq!(idle.status(), Status::Idle);
    assert!(is_stale(&idle, now(), after));

    // Liveness watches a session with a PID; an Ended session is done.
    let with_pid = reduce(None, &prompt("s3", "c", NOW - 2 * DAY_US, Some(PID)));
    assert!(!is_stale(&with_pid, now(), after));
    let done = reduce(None, &ended("s4", "d", NOW - 2 * DAY_US));
    assert!(!is_stale(&done, now(), after));

    // The synthetic end is a `session.ended` that ends it, once.
    let end = synthetic_end(&working, STALE_REASON, now());
    let stale = reduce(Some(working.clone()), &end);
    assert_eq!(stale.status(), Status::Ended);
    assert_eq!(stale.status_since(), now());
    assert_eq!(text(stale.facts().end_reason.get()), Some("stale"));
    assert_eq!(
        synthetic_end(&working, STALE_REASON, at(NOW + 1)).id,
        end.id
    );
    // A newer `session.started` (a resume) still brings it back.
    let resumed = reduce(Some(stale), &started("s1", "f", NOW + 1, None));
    assert_eq!(resumed.status(), Status::Idle);
}

#[test]
fn a_pass_ends_stale_sessions_once_and_a_rebuild_keeps_them_ended() {
    let mut db = Db::new();
    let mut needs_you = permission("waiting", "w1", NOW - 2 * DAY_US);
    needs_you.tool = ReportingTool::OtherAgent {
        name: "agent".to_owned(),
    };
    db.append(&[
        prompt("silent", "a", NOW - 2 * DAY_US, None),
        needs_you,
        prompt("recent", "b", NOW - HOUR_US, None),
        prompt("watched", "c", NOW - 2 * DAY_US, Some(5)),
    ]);

    let report = db.run(&config());

    assert_eq!(report.ended_stale, 2);
    for id in ["silent", "waiting"] {
        let state = db.session(id).unwrap();
        assert_eq!(state.status(), Status::Ended, "{id}");
        assert_eq!(text(state.facts().end_reason.get()), Some("stale"));
    }
    assert_eq!(
        db.session("waiting").unwrap().facts().tool.get(),
        Some(&ReportingTool::OtherAgent {
            name: "agent".to_owned()
        })
    );
    assert_eq!(db.session("recent").unwrap().status(), Status::Working);
    assert_eq!(db.session("watched").unwrap().status(), Status::Working);
    assert_eq!(db.run(&config()).ended_stale, 0);
    assert_eq!(db.event_ids("silent").len(), 2);

    db.writer.rebuild().unwrap();
    assert_eq!(db.session("silent").unwrap().status(), Status::Ended);
}

#[test]
fn vacuum_runs_in_bounded_steps() {
    let mut db = Db::new();
    let filler = "x".repeat(4000);
    let events: Vec<_> = (0..400)
        .map(|n| {
            let mut event = prompt("s1", &format!("e{n}"), DAY_US + n, Some(PID));
            event.cwd = Some(filler.clone());
            event
        })
        .collect();
    db.append(&events);
    let config = RetentionConfig {
        vacuum_pages: 16,
        vacuum_steps: 3,
        ..config()
    };

    let report = db.run(&config);

    assert_eq!(report.deleted_events, 400);
    assert_eq!(report.freed_pages, 48, "three steps of 16 pages");
    assert!(report.free_pages_left > 0);
    // One step frees at most its pages.
    let step = db.pass.vacuum_step(5).unwrap();
    assert_eq!(step.freed(), 5);
    // Later passes go on where it stopped, until nothing is left.
    let left = step.after;
    let mut freed = 0;
    for _ in 0..100 {
        let report = db.run(&config);
        freed += report.freed_pages;
        if report.free_pages_left == 0 {
            break;
        }
    }
    assert_eq!(freed, left);
    assert_eq!(db.pass.free_pages().unwrap(), 0);
}

#[test]
fn a_pass_stops_between_batches_when_asked() {
    let mut db = Db::new();
    let events: Vec<_> = (0..30)
        .map(|n| prompt("s1", &format!("e{n}"), DAY_US + n, Some(PID)))
        .collect();
    db.append(&events);
    let calls = Mutex::new(0);
    let stop = || {
        let mut calls = calls.lock().unwrap();
        *calls += 1;
        *calls > 2
    };
    let config = RetentionConfig {
        batch: 10,
        ..config()
    };
    let report = run_pass(
        &mut db.pass,
        &mut db.writer,
        &config,
        now(),
        &watchable,
        &stop,
    )
    .unwrap();
    assert!(report.interrupted);
    assert_eq!(report.deleted_events, 20);
}

/// The writer waits at most one batch, however loaded the machine is (issue #199 replaced a
/// wall-clock version of this test). Checked at every point where a pass yields to ingest (its
/// `stop` check, before each batch and vacuum step), without timing anything:
///
/// - the write lock is free there, so no transaction spans two batches;
/// - an ingest append on another connection commits there;
/// - the backlog shrank by at most one batch since the last yield.
///
/// A pass that held one transaction for the whole pass, or deleted without a bound, fails.
#[test]
fn a_pass_never_blocks_ingest_for_long() {
    let mut db = Db::new();
    // A backlog by age, across 50 sessions, stored in bulk.
    let aged: Vec<_> = (0..10_000_u64)
        .map(|n| {
            prompt(
                &format!("old-{}", n % 50),
                &format!("old-{n}"),
                DAY_US + n,
                Some(PID),
            )
        })
        .collect();
    db.append_at(DAY_US + 10_000, &aged);
    // Ended sessions with more events than a batch each, deleted with their session.
    let mut gone = Vec::new();
    for s in 0..3 {
        let id = format!("gone-{s}");
        gone.push(started(
            &id,
            &format!("{id}-a"),
            NOW - 9 * DAY_US,
            Some(PID),
        ));
        gone.extend(
            (1..=1200).map(|n| prompt(&id, &format!("{id}-{n}"), NOW - 9 * DAY_US + n, Some(PID))),
        );
        gone.push(ended(&id, &format!("{id}-z"), NOW - 8 * DAY_US));
    }
    db.append_at(NOW - 8 * DAY_US, &gone);
    let total = aged.len() + gone.len();

    let config = config();
    let batch = config.batch;
    let reader = Connection::open(&db.path).unwrap();
    let backlog = || -> usize {
        let count: i64 = reader
            .query_row(
                "SELECT COUNT(*) FROM events WHERE session_id <> 'live'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        usize::try_from(count).unwrap()
    };
    assert_eq!(backlog(), total);
    // Fails at once, rather than after a busy timeout, while another connection writes.
    let probe = Connection::open(&db.path).unwrap();
    probe.busy_timeout(Duration::ZERO).unwrap();
    let ingest = RefCell::new(Store::open(&db.path).unwrap());
    let left = Cell::new(total);
    let largest = Cell::new(0);
    let yields = Cell::new(0_u64);
    let shrank = |now: usize| {
        let deleted = left.get().checked_sub(now).unwrap();
        assert!(
            deleted <= batch,
            "one step deleted {deleted} events, more than a batch of {batch}"
        );
        largest.set(largest.get().max(deleted));
        left.set(now);
    };
    let stop = || {
        if let Err(error) = probe.execute_batch("BEGIN IMMEDIATE; ROLLBACK;") {
            panic!("the pass held the write lock between batches: {error}");
        }
        let n = yields.get();
        ingest
            .borrow_mut()
            .append(&prompt("live", &format!("live-{n}"), NOW + n, Some(2)))
            .unwrap();
        yields.set(n + 1);
        shrank(backlog());
        false
    };

    let report = run_pass(
        &mut db.pass,
        &mut db.writer,
        &config,
        now(),
        &watchable,
        &stop,
    )
    .unwrap();
    // The last batch, after the last yield.
    shrank(backlog());

    assert_eq!(report.deleted_events, total);
    assert_eq!(report.deleted_sessions.len(), 3);
    assert_eq!(left.get(), 0);
    // Full batches, so the bound was reached, and ingest got in before each.
    assert_eq!(largest.get(), batch);
    let yields = usize::try_from(yields.get()).unwrap();
    assert!(
        yields >= total / batch,
        "{yields} yields for {total} events"
    );
    assert_eq!(ingest.borrow().events(&key("live")).unwrap().len(), yields);
}

#[test]
fn the_server_runs_a_pass_at_startup_and_reports_deleted_sessions() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("data/nakama.db");
    {
        let mut store = Store::open(&database).unwrap();
        store.set_clock(Arc::new(|| Timestamp::from_micros(NOW - 9 * DAY_US)));
        store
            .append_all(&[
                started("gone", "g1", NOW - 10 * DAY_US, Some(PID)),
                ended("gone", "g2", NOW - 9 * DAY_US),
                prompt("stale", "s1", NOW - 2 * DAY_US, None),
            ])
            .unwrap();
    }
    let mut ingest = IngestConfig::new(dir.path().join("nakama.sock"), database.clone());
    ingest.retention = Some(config());
    let mut server = IngestServer::bind(&ingest).unwrap();
    server.set_clock(Arc::new(now));
    let (removed_tx, removed) = std_mpsc::channel();
    server.on_removed(move |keys| removed_tx.send(keys).unwrap());
    let changes = Arc::new(Mutex::new(Vec::<SessionState>::new()));
    let seen = Arc::clone(&changes);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (shutdown, stop) = tokio::sync::oneshot::channel::<()>();
    let task = runtime.spawn(server.run(
        move |changed| seen.lock().unwrap().extend(changed),
        async move {
            let _ = stop.await;
        },
    ));

    let keys = removed.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(keys, [key("gone")]);
    shutdown.send(()).unwrap();
    runtime.block_on(task).unwrap().unwrap();

    // The stale session was ended through the store thread, and reported like any change.
    assert!(
        changes
            .lock()
            .unwrap()
            .iter()
            .any(|state| state.key() == &key("stale") && state.status() == Status::Ended)
    );
    let store = Store::open(&database).unwrap();
    assert_eq!(store.session(&key("gone")).unwrap(), None);
    assert_eq!(
        store.session(&key("stale")).unwrap().unwrap().status(),
        Status::Ended
    );
}

#[test]
fn a_session_resumed_during_the_pass_keeps_its_events() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 10 * DAY_US, Some(PID)),
        prompt("s1", "b", NOW - 10 * DAY_US + 1, Some(PID)),
        prompt("s1", "c", NOW - 10 * DAY_US + 2, Some(PID)),
        ended("s1", "d", NOW - 9 * DAY_US),
    ]);
    let cutoff = Timestamp::from_micros(NOW - 7 * DAY_US);
    assert_eq!(db.pass.ended_before(cutoff, 10).unwrap(), [key("s1")]);
    // The pass deletes a first batch; then the session resumes.
    assert_eq!(
        db.pass
            .delete_session_events(&key("s1"), cutoff, 1)
            .unwrap(),
        1
    );
    db.append_at(NOW, &[started("s1", "e", NOW, Some(2))]);
    assert_eq!(
        db.pass
            .delete_session_events(&key("s1"), cutoff, 10)
            .unwrap(),
        0
    );
    assert_eq!(db.event_ids("s1"), ["b", "c", "d", "e"]);
    // A redelivered event is still a duplicate.
    assert_eq!(
        db.writer
            .append(&prompt("s1", "c", NOW - 10 * DAY_US + 2, Some(PID)))
            .unwrap(),
        None
    );
}

#[test]
fn a_session_whose_events_were_partly_deleted_rebuilds_from_its_facts() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 10 * DAY_US, Some(PID)),
        prompt("s1", "b", NOW - 10 * DAY_US + 1, Some(PID)),
        ended("s1", "c", NOW - 9 * DAY_US),
    ]);
    let cutoff = Timestamp::from_micros(NOW - 7 * DAY_US);
    // Interrupted after its first batch, before the session itself was deleted.
    assert_eq!(
        db.pass
            .delete_session_events(&key("s1"), cutoff, 1)
            .unwrap(),
        1
    );
    db.writer.rebuild().unwrap();
    let state = db.session("s1").unwrap();
    assert_eq!(state.title(), Some("Fix the parser"));
    assert_eq!(
        state.first_event_at(),
        Timestamp::from_micros(NOW - 10 * DAY_US)
    );
    assert_eq!(state.status(), Status::Ended);
}

/// Events of the Claude Desktop session `id` in host session `host`, started with `source`.
fn in_host(id: &str, event_id: &str, at: u64, host: &str, source: &str) -> SessionEvent {
    let mut event = started(id, event_id, at, Some(PID));
    event.host_session_id = Some(host.to_owned());
    event.host_title = Some("Desktop title".to_owned());
    if let EventBody::SessionStarted(body) = &mut event.body {
        body.title = None;
        body.source = Some(source.to_owned());
    }
    event
}

#[test]
fn a_nested_session_stays_nested_once_its_owner_is_deleted() {
    let mut db = Db::new();
    db.append(&[
        in_host("owner", "o1", NOW - 10 * DAY_US, "host-a", "startup"),
        ended("owner", "o2", NOW - 9 * DAY_US),
        // A `claude -p` from the owner's shell, which inherited its host session id.
        in_host("nested", "n1", NOW - HOUR_US, "host-a", "startup"),
    ]);
    let nested = db.session("nested").unwrap();
    assert!(nested.facts().host_link.nested);
    assert_eq!(nested.title(), None);

    let report = db.run(&config());
    assert_eq!(report.deleted_sessions, [key("owner")]);

    // Its events are all kept: a rebuild leaves it exactly as stored (FR-6).
    db.writer.rebuild().unwrap();
    assert_eq!(db.session("nested").as_ref(), Some(&nested));
    // And a new event of it does not promote it.
    let mut next = prompt("nested", "n2", NOW, Some(PID));
    next.host_session_id = Some("host-a".to_owned());
    db.append(&[next]);
    assert!(db.session("nested").unwrap().facts().host_link.nested);
}

#[test]
fn a_trimmed_owner_that_moved_on_keeps_its_first_host_session() {
    let mut db = Db::new();
    let mut moved = prompt("owner", "o3", NOW - HOUR_US, Some(2));
    moved.host_session_id = Some("host-b".to_owned());
    db.append(&[
        in_host("owner", "o1", NOW - 10 * DAY_US, "host-a", "startup"),
        // Resumed in another host session.
        in_host("owner", "o2", NOW - 9 * DAY_US, "host-b", "resume"),
        moved,
        in_host("nested", "n1", NOW - 2 * DAY_US, "host-a", "startup"),
    ]);
    let nested = db.session("nested").unwrap();
    assert!(nested.facts().host_link.nested);

    db.run(&config());
    db.writer.rebuild().unwrap();

    assert_eq!(db.session("nested").as_ref(), Some(&nested));
    let owner = db.session("owner").unwrap();
    assert_eq!(owner.host_session_id(), Some("host-b"));
    assert_eq!(
        owner.first_reported("host-a").map(OrderKey::timestamp),
        Some(Timestamp::from_micros(NOW - 10 * DAY_US))
    );
}

#[test]
fn deleting_ended_sessions_uses_the_index_and_drops_their_children_rows() {
    let mut db = Db::new();
    let mut call = event(
        "parent",
        "p2",
        NOW - 9 * DAY_US,
        Some(PID),
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("call-1".to_owned()),
            tool_name: "start_session".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: Some(ChildSession {
                host_session_id: "host-child".to_owned(),
                title: None,
            }),
            ..Default::default()
        }),
    );
    call.host_session_id = Some("host-parent".to_owned());
    db.append(&[
        in_host("parent", "p1", NOW - 10 * DAY_US, "host-parent", "startup"),
        call,
        ended("parent", "p3", NOW - 9 * DAY_US + 1),
    ]);
    assert_eq!(db.count("SELECT COUNT(*) FROM session_children"), 1);

    assert_eq!(db.run(&config()).deleted_sessions, [key("parent")]);
    assert_eq!(db.count("SELECT COUNT(*) FROM session_children"), 0);
    assert_eq!(db.count("SELECT COUNT(*) FROM session_hosts"), 0);
    // No other session is left in its host sessions: nothing kept for ownership.
    assert_eq!(db.count("SELECT COUNT(*) FROM deleted_host_reports"), 0);

    let conn = Connection::open(&db.path).unwrap();
    for table in ["session_hosts", "session_children"] {
        let plan: String = conn
            .query_row(
                &format!(
                    "EXPLAIN QUERY PLAN DELETE FROM {table}
                     WHERE source = 'claude-code' AND session_id = 'x'"
                ),
                [],
                |row| row.get(3),
            )
            .unwrap();
        assert!(plan.contains("INDEX"), "{table}: {plan}");
    }
}

#[test]
fn an_ended_session_keeps_its_end_once_the_end_event_is_deleted() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 10 * DAY_US, Some(PID)),
        ended("s1", "b", NOW - 5 * DAY_US),
    ]);
    let config = RetentionConfig {
        events: Duration::from_hours(48),
        ended_sessions: Duration::from_hours(30 * 24),
        ..config()
    };
    assert_eq!(db.run(&config).deleted_events, 2);
    db.writer.rebuild().unwrap();
    let state = db.session("s1").unwrap();
    assert_eq!(state.status(), Status::Ended);
    assert_eq!(text(state.facts().end_reason.get()), Some("logout"));
    assert_eq!(
        state.status_since(),
        Timestamp::from_micros(NOW - 5 * DAY_US)
    );
}

#[test]
fn retention_counts_from_when_events_and_ends_were_stored() {
    let mut db = Db::new();
    // Dated a month ahead by a producer's clock, stored at NOW.
    db.append_at(NOW, &[prompt("ahead", "f1", NOW + 30 * DAY_US, Some(PID))]);
    // Dated a month back, stored at NOW.
    db.append_at(
        NOW,
        &[
            started("behind", "b1", NOW - 31 * DAY_US, Some(PID)),
            ended("behind", "b2", NOW - 30 * DAY_US),
        ],
    );

    let report = db.run_at(NOW + HOUR_US, &config());
    assert!(
        report.deleted_sessions.is_empty(),
        "ended an hour ago, as stored"
    );
    assert_eq!(db.event_ids("ahead"), ["f1"]);

    // A rebuild keeps when the end was stored.
    db.writer
        .set_clock(Arc::new(|| Timestamp::from_micros(NOW + 6 * DAY_US)));
    db.writer.rebuild().unwrap();

    let report = db.run_at(NOW + 7 * DAY_US + 1, &config());
    assert_eq!(report.deleted_sessions, [key("behind")]);
    assert!(db.event_ids("ahead").is_empty(), "aged out as stored");
}

#[test]
fn rows_of_unknown_sources_never_fill_a_batch() {
    let mut db = Db::new();
    db.append(&[
        started("s1", "a", NOW - 10 * DAY_US, Some(PID)),
        ended("s1", "b", NOW - 9 * DAY_US),
    ]);
    let conn = Connection::open(&db.path).unwrap();
    for n in 0..3 {
        conn.execute(
            "INSERT INTO sessions (source, session_id, status, status_since_us,
                 first_event_at_us, last_event_at_us, state, ended_seen_us)
             VALUES ('another-agent', ?1, 'ended', 0, 0, 0, '{}', 0)",
            [format!("x{n}")],
        )
        .unwrap();
    }
    let cutoff = Timestamp::from_micros(NOW - 7 * DAY_US);
    assert_eq!(db.pass.ended_before(cutoff, 1).unwrap(), [key("s1")]);
}

#[test]
fn a_stale_session_that_works_again_is_revived_and_kept() {
    let mut db = Db::new();
    db.append(&[prompt("quiet", "a", NOW - 2 * DAY_US, None)]);
    assert_eq!(db.run(&config()).ended_stale, 1);
    assert_eq!(db.session("quiet").unwrap().status(), Status::Ended);

    // It was only quiet: its next turn revives it.
    db.append(&[prompt("quiet", "b", NOW + HOUR_US, None)]);
    let state = db.session("quiet").unwrap();
    assert_eq!(state.status(), Status::Working);
    assert_eq!(
        state.facts().end_reason.get().map(String::as_str),
        Some("stale")
    );

    // A week later it is not deleted as an ended session.
    let report = db.run_at(NOW + 8 * DAY_US, &config());
    assert!(report.deleted_sessions.is_empty());
    assert!(db.session("quiet").is_some());
    // Silent a week since, it was ended as stale again; a rebuild agrees.
    let status = db.session("quiet").unwrap().status();
    assert_eq!(status, Status::Ended);
    db.writer.rebuild().unwrap();
    assert_eq!(db.session("quiet").unwrap().status(), status);
}

#[test]
fn only_a_stale_end_is_soft() {
    let quiet = reduce(None, &prompt("s1", "a", NOW - 2 * DAY_US, None));
    let stale = reduce(
        Some(quiet),
        &synthetic_end(
            &reduce(None, &prompt("s1", "a", NOW - 2 * DAY_US, None)),
            STALE_REASON,
            now(),
        ),
    );
    // An older event, arriving late, does not revive it.
    let late = reduce(
        Some(stale.clone()),
        &finished("s1", "late", NOW - DAY_US, None),
    );
    assert_eq!(late.status(), Status::Ended);
    // A newer one does, whatever it is.
    for event in [
        prompt("s1", "p", NOW + 1, None),
        finished("s1", "f", NOW + 1, None),
        permission("s1", "q", NOW + 1),
    ] {
        assert_ne!(
            reduce(Some(stale.clone()), &event).status(),
            Status::Ended,
            "{}",
            event.id
        );
    }
    // A hook's end stays hard: only a `session.started` reopens it.
    let logged_out = reduce(None, &ended("s1", "e", NOW));
    let after = reduce(Some(logged_out), &prompt("s1", "p", NOW + 1, Some(PID)));
    assert_eq!(after.status(), Status::Ended);
    // A hard end after a stale one is hard again.
    let hard = reduce(Some(stale), &ended("s1", "e", NOW + 2));
    assert_eq!(
        reduce(Some(hard), &prompt("s1", "p2", NOW + 3, None)).status(),
        Status::Ended
    );
}

#[test]
fn the_known_sources_name_every_source() {
    for source in [Source::ClaudeCode, Source::OpenCode] {
        // A new source fails to compile here until it is added to the list above and below.
        match source {
            Source::ClaudeCode | Source::OpenCode => {}
        }
        let name = serde_json::to_value(source).unwrap();
        let quoted = format!("'{}'", name.as_str().unwrap());
        assert!(
            crate::store::KNOWN_SOURCES_FOR_TESTS.contains(&quoted),
            "{quoted} is missing"
        );
    }
}

#[test]
fn a_session_dated_in_the_future_still_goes_stale() {
    let mut db = Db::new();
    // A month ahead by a producer's clock, stored two days ago.
    db.append_at(
        NOW - 2 * DAY_US,
        &[prompt("ahead", "a", NOW + 30 * DAY_US, None)],
    );
    assert_eq!(db.run(&config()).ended_stale, 1);
    assert_eq!(db.session("ahead").unwrap().status(), Status::Ended);
}
