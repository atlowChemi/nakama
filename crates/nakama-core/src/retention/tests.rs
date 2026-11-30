//! Retention and staleness tests: every rule with a fake clock, rebuilds after deletion, the
//! bounded vacuum, ingest running alongside a pass, and the server's schedule. Every database is
//! in a temporary directory.

use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nakama_schema::{
    AttentionRequested, ChildSession, EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded,
    SessionEvent, SessionKey, SessionStarted, Source, Timestamp, ToolFinished, ToolOutcome,
    TurnFinished, TurnStarted,
};
use rusqlite::Connection;
use tempfile::TempDir;

use super::{PassReport, RetentionConfig, STALE_REASON, Writer, is_stale, run_pass, synthetic_end};
use crate::ingest::{IngestConfig, IngestServer};
use crate::reducer::{SessionState, Status, reduce};
use crate::store::Store;

const DAY_US: u64 = 24 * 60 * 60 * 1_000_000;
const HOUR_US: u64 = 60 * 60 * 1_000_000;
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

    fn append(&mut self, events: &[SessionEvent]) {
        self.writer.append_all(events).unwrap();
    }

    fn run(&mut self, config: &RetentionConfig) -> PassReport {
        run_pass(&mut self.pass, &mut self.writer, config, now(), &|| false).unwrap()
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
        started("s1", "old", window - 1, Some(1)),
        prompt("s1", "edge", window, Some(1)),
        finished("s1", "new", NOW - HOUR_US, Some(1)),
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
        started("s1", "a", NOW - 3 * DAY_US, Some(1)),
        prompt("s1", "b", NOW - DAY_US, Some(1)),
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
        .map(|n| prompt("s1", &format!("e{n}"), DAY_US + n, Some(1)))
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
    db.append(&[
        // Started ten days ago; its latest turn began an hour ago.
        desktop,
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

    let report = db.run(&config());
    assert_eq!(report.deleted_events, 4);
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
        Some(1),
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("call-1".to_owned()),
            tool_name: "start_session".to_owned(),
            outcome: ToolOutcome::Succeeded,
            child_session: Some(ChildSession {
                host_session_id: "host-child".to_owned(),
                title: Some("Child task".to_owned()),
            }),
        }),
    );
    starting_call.host_session_id = Some("host-parent".to_owned());
    let mut child_start = started("child", "c1", NOW - 9 * DAY_US + 10, Some(2));
    child_start.host_session_id = Some("host-child".to_owned());
    let mut child_prompt = prompt("child", "c2", NOW - HOUR_US, Some(2));
    child_prompt.host_session_id = Some("host-child".to_owned());
    db.append(&[
        started("parent", "p1", NOW - 10 * DAY_US, Some(1)),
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
    let mut gone = started("gone", "g1", window - 3 * DAY_US, Some(1));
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
    let mut events = vec![started("gone", "g0", NOW - 9 * DAY_US, Some(1))];
    events.extend((1..10).map(|n| prompt("gone", &format!("g{n}"), NOW - 9 * DAY_US + n, Some(1))));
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
        started("s1", "a", NOW - 10 * DAY_US, Some(1)),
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
    let with_pid = reduce(None, &prompt("s3", "c", NOW - 2 * DAY_US, Some(1)));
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
            let mut event = prompt("s1", &format!("e{n}"), DAY_US + n, Some(1));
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
        .map(|n| prompt("s1", &format!("e{n}"), DAY_US + n, Some(1)))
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
    let report = run_pass(&mut db.pass, &mut db.writer, &config, now(), &stop).unwrap();
    assert!(report.interrupted);
    assert_eq!(report.deleted_events, 20);
}

/// Ingest commits one event at a time on its own connection, a few thousand a second, while a
/// pass deletes a large backlog on another: no commit waits long, and the pass gets through.
#[test]
fn a_pass_never_blocks_ingest_for_long() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nakama.db");
    {
        let mut store = Store::open(&path).unwrap();
        for chunk in 0..40_u64 {
            let events: Vec<_> = (0..1000_u64)
                .map(|n| {
                    let at = DAY_US + chunk * 1000 + n;
                    let session = format!("old-{}", n % 50);
                    prompt(&session, &format!("old-{chunk}-{n}"), at, Some(1))
                })
                .collect();
            store.append_all(&events).unwrap();
        }
    }

    let pass_path = path.clone();
    let pass = std::thread::spawn(move || {
        let mut store = Store::open(&pass_path).unwrap();
        let mut writer = Store::open(&pass_path).unwrap();
        let config = RetentionConfig {
            pause: Duration::from_millis(1),
            ..RetentionConfig::default()
        };
        let started = Instant::now();
        let report = run_pass(&mut store, &mut writer, &config, now(), &|| false).unwrap();
        (report, started.elapsed())
    });

    let mut ingest = Store::open(&path).unwrap();
    let mut slowest = Duration::ZERO;
    let mut appended = 0_u64;
    while !pass.is_finished() || appended < 50 {
        let event = prompt("live", &format!("live-{appended}"), NOW + appended, Some(2));
        let start = Instant::now();
        ingest.append(&event).unwrap();
        slowest = slowest.max(start.elapsed());
        appended += 1;
        // A busy producer, not one that holds the lock back to back.
        std::thread::sleep(Duration::from_micros(200));
    }
    let (report, took) = pass.join().unwrap();

    assert_eq!(report.deleted_events, 40_000);
    assert_eq!(
        ingest.events(&key("live")).unwrap().len(),
        usize::try_from(appended).unwrap()
    );
    assert!(
        slowest < Duration::from_millis(500),
        "an append waited {slowest:?} during a {took:?} pass"
    );
}

#[test]
fn the_server_runs_a_pass_at_startup_and_reports_deleted_sessions() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("data/nakama.db");
    {
        let mut store = Store::open(&database).unwrap();
        store
            .append_all(&[
                started("gone", "g1", NOW - 10 * DAY_US, Some(1)),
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
