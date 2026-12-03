//! Liveness unit tests: the kqueue on real child processes (never a process the test did not
//! start), and the tracker's bookkeeping against a store. The server end to end is in
//! `tests/ingest_liveness.rs`.

use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded, SessionEvent, SessionKey,
    SessionStarted, Source, Timestamp, TurnStarted,
};

use super::kqueue::{Kqueue, WatchError};
use super::{
    LiveTable, LivenessConfig, PROCESS_EXITED_REASON, ProcessTable, Tracker, tolerance_micros,
    watchable,
};
use crate::launcher::Launcher;
use crate::reducer::{SessionState, Status};
use crate::store::{Intake, Store};

/// A child process that lives until killed, and is killed and reaped when dropped, so no test
/// leaves one behind.
struct Sleeper(Child);

impl Sleeper {
    fn start() -> Self {
        Self(
            Command::new("/bin/sleep")
                .arg("600")
                .spawn()
                .expect("start a child process"),
        )
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Kills the process without reaping it: the kernel reports the exit at once.
    fn kill(&mut self) {
        self.0.kill().expect("kill the child");
    }

    /// Kills and reaps the process, so its PID no longer names any process.
    fn reap(&mut self) {
        let _ = self.0.kill();
        self.0.wait().expect("reap the child");
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn event(
    session: &str,
    id: &str,
    at: Timestamp,
    pid: Option<u32>,
    body: EventBody,
) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: at,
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

fn started(session: &str, id: &str, at: Timestamp, pid: u32) -> SessionEvent {
    event(
        session,
        id,
        at,
        Some(pid),
        EventBody::SessionStarted(SessionStarted::default()),
    )
}

fn turn(session: &str, id: &str, at: Timestamp, pid: u32) -> SessionEvent {
    event(
        session,
        id,
        at,
        Some(pid),
        EventBody::TurnStarted(TurnStarted::default()),
    )
}

fn ended(session: &str, id: &str, at: Timestamp) -> SessionEvent {
    event(
        session,
        id,
        at,
        None,
        EventBody::SessionEnded(SessionEnded { reason: None }),
    )
}

/// Microseconds after `at`.
fn after(at: Timestamp, micros: u64) -> Timestamp {
    Timestamp::from_micros(at.as_micros() + micros)
}

fn tracker() -> Tracker {
    tracker_with(&LivenessConfig::default())
}

fn tracker_with(config: &LivenessConfig) -> Tracker {
    tracker_reading(config, Box::new(LiveTable))
}

fn tracker_reading(config: &LivenessConfig, table: Box<dyn ProcessTable>) -> Tracker {
    super::new(config, table, Arc::default()).expect("kqueue").0
}

/// Applies `events` to `store` and has `tracker` follow what changed; returns the sessions whose
/// process is gone.
fn apply(store: &mut Store, tracker: &mut Tracker, events: &[SessionEvent]) -> Vec<SessionKey> {
    let changed = store.append_all(events).expect("append");
    keys(&tracker.observe(&changed))
}

fn keys(states: &[SessionState]) -> Vec<SessionKey> {
    states.iter().map(|state| state.key().clone()).collect()
}

/// Waits up to `limit` for the queue to report exits.
fn exits_within(queue: &Kqueue, limit: Duration) -> Vec<u32> {
    queue.wait(Some(limit)).expect("wait")
}

#[test]
fn the_kqueue_reports_a_killed_child_within_a_second() {
    let queue = Kqueue::new().unwrap();
    let mut child = Sleeper::start();
    queue.watch(child.pid()).unwrap();
    let begun = Instant::now();
    child.kill();
    let exited = exits_within(&queue, Duration::from_secs(1));
    assert_eq!(exited, vec![child.pid()]);
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
}

#[test]
fn a_reaped_process_cannot_be_watched() {
    let queue = Kqueue::new().unwrap();
    let mut child = Sleeper::start();
    child.reap();
    assert!(matches!(queue.watch(child.pid()), Err(WatchError::Gone)));
    assert!(matches!(queue.watch(0), Err(WatchError::Gone)));
}

#[test]
fn a_forgotten_process_is_not_reported_and_a_wake_ends_the_wait() {
    let queue = Kqueue::new().unwrap();
    let mut child = Sleeper::start();
    queue.watch(child.pid()).unwrap();
    queue.forget(child.pid());
    child.kill();
    assert!(exits_within(&queue, Duration::from_millis(200)).is_empty());
    // Forgetting again, or what was never watched, is harmless.
    queue.forget(child.pid());
    queue.forget(1);

    let queue = Arc::new(queue);
    let waker = Arc::clone(&queue);
    let begun = Instant::now();
    let thread = std::thread::spawn(move || waker.wait(None).unwrap());
    std::thread::sleep(Duration::from_millis(50));
    queue.wake().unwrap();
    assert!(thread.join().unwrap().is_empty());
    assert!(begun.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_live_session_is_watched_until_it_ends() {
    let child = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let now = Timestamp::now();
    assert!(
        apply(
            &mut store,
            &mut tracker,
            &[started("a", "a1", now, child.pid())]
        )
        .is_empty()
    );
    assert_eq!(tracker.watched(), 1);
    // More events of the same process change nothing.
    assert!(
        apply(
            &mut store,
            &mut tracker,
            &[turn("a", "a2", after(now, 1), child.pid())]
        )
        .is_empty()
    );
    assert_eq!(tracker.watched(), 1);
    // The hook's end: the process is no longer watched.
    assert!(apply(&mut store, &mut tracker, &[ended("a", "a3", after(now, 2))]).is_empty());
    assert_eq!(tracker.watched(), 0);
    // Its exit then finds no session.
    assert!(tracker.exited(&[child.pid()]).is_empty());
}

#[test]
fn one_process_is_watched_once_for_all_its_sessions() {
    // The terminal's `/clear`: one process, consecutive sessions.
    let child = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let now = Timestamp::now();
    apply(
        &mut store,
        &mut tracker,
        &[
            started("a", "a1", now, child.pid()),
            started("b", "b1", after(now, 1), child.pid()),
        ],
    );
    assert_eq!(tracker.watched(), 1);
    apply(&mut store, &mut tracker, &[ended("a", "a2", after(now, 2))]);
    assert_eq!(tracker.watched(), 1, "b is still on it");
    let mut on = tracker.exited(&[child.pid()]);
    on.sort_by(|left, right| left.0.id.cmp(&right.0.id));
    assert_eq!(on, vec![(key("b"), child.pid())]);
    assert_eq!(tracker.watched(), 0);
}

#[test]
fn a_session_moves_to_its_new_process() {
    let old = Sleeper::start();
    let new = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let now = Timestamp::now();
    apply(
        &mut store,
        &mut tracker,
        &[started("a", "a1", now, old.pid())],
    );
    apply(
        &mut store,
        &mut tracker,
        &[started("a", "a2", after(now, 10), new.pid())],
    );
    assert_eq!(tracker.watched(), 1, "the old process is forgotten");
    assert!(tracker.exited(&[old.pid()]).is_empty());
    assert_eq!(tracker.exited(&[new.pid()]), vec![(key("a"), new.pid())]);
}

#[test]
fn a_session_whose_process_is_gone_is_reported_at_once() {
    let mut child = Sleeper::start();
    let now = Timestamp::now();
    child.reap();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("a", "a1", now, child.pid())],
    );
    assert_eq!(gone, vec![key("a")]);
    assert_eq!(tracker.watched(), 0);
}

#[test]
fn a_pid_another_process_holds_is_not_trusted() {
    let child = Sleeper::start();
    let start = nakama_proc::info(child.pid()).unwrap().started_micros;
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    // Nothing recorded: an event older than the process holding the PID, by more than the wall
    // clock may step back, was sent by another.
    let before = Timestamp::from_micros(start - tolerance_micros() - 1);
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("a", "a1", before, child.pid())],
    );
    assert_eq!(gone, vec![key("a")]);
    assert_eq!(tracker.watched(), 0);

    // A recorded start time that differs: the process that sent the events is gone.
    let mut intake = Recording(Some(Timestamp::from_micros(start - 1)));
    let changed = store
        .append_all_with(
            &[started("b", "b1", Timestamp::now(), child.pid())],
            &mut intake,
        )
        .unwrap();
    assert_eq!(keys(&tracker.observe(&changed)), vec![key("b")]);
    assert_eq!(tracker.watched(), 0);

    // The same recorded start time: watched, and a later session of another start time on the
    // same PID is not.
    let mut intake = Recording(Some(Timestamp::from_micros(start)));
    let changed = store
        .append_all_with(
            &[started("c", "c1", Timestamp::now(), child.pid())],
            &mut intake,
        )
        .unwrap();
    assert!(tracker.observe(&changed).is_empty());
    assert_eq!(tracker.watched(), 1);
    let mut intake = Recording(Some(Timestamp::from_micros(start + 1)));
    let changed = store
        .append_all_with(
            &[started("d", "d1", Timestamp::now(), child.pid())],
            &mut intake,
        )
        .unwrap();
    assert_eq!(keys(&tracker.observe(&changed)), vec![key("d")]);
    // Nothing recorded, and sent before the watched process started: from another process.
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("e", "e1", before, child.pid())],
    );
    assert_eq!(gone, vec![key("e")]);
    assert_eq!(tracker.watched(), 1);
    // Within the tolerance: the clock may have stepped back, so it is trusted.
    let stepped = Timestamp::from_micros(start - tolerance_micros());
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("f", "f1", stepped, child.pid())],
    );
    assert!(gone.is_empty());
    assert_eq!(tracker.exited(&[child.pid()]).len(), 2, "c and f");
}

#[test]
fn a_fresh_tracker_trusts_a_session_within_the_clock_tolerance() {
    let child = Sleeper::start();
    let start = nakama_proc::info(child.pid()).unwrap().started_micros;
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let stepped = Timestamp::from_micros(start - tolerance_micros());
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("a", "a1", stepped, child.pid())],
    );
    assert!(gone.is_empty());
    assert_eq!(tracker.watched(), 1);
}

#[test]
fn launchd_and_pids_past_the_cap_are_not_watched() {
    let first = Sleeper::start();
    let second = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker_with(&LivenessConfig {
        max_processes: 1,
        batch: 1,
    });
    let now = Timestamp::now();
    let gone = apply(
        &mut store,
        &mut tracker,
        &[
            started("init", "i1", now, 1),
            started("a", "a1", now, first.pid()),
            started("b", "b1", now, second.pid()),
        ],
    );
    assert!(gone.is_empty());
    assert_eq!(tracker.watched(), 1);
    // Past the cap: staleness covers it, as if it had no PID. `launchd` is never watchable.
    let stored = |id: &str| store.session(&key(id)).unwrap().unwrap();
    assert!(tracker.unwatched.watches(&stored("a")));
    assert!(!tracker.unwatched.watches(&stored("b")));
    assert!(!tracker.unwatched.watches(&stored("init")));
    assert!(!watchable(&stored("init")));
    assert_eq!(
        tracker.exited(&[first.pid()]),
        vec![(key("a"), first.pid())]
    );
    assert!(tracker.exited(&[second.pid(), 1]).is_empty());
    // Once it ends, it is no longer marked.
    apply(&mut store, &mut tracker, &[ended("b", "b2", after(now, 1))]);
    assert!(!tracker.unwatched.keys().contains(&key("b")));
}

#[test]
fn an_ignored_session_is_never_watched() {
    let child = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let changed = store
        .append_all_with(
            &[started("a", "a1", Timestamp::now(), child.pid())],
            &mut IgnoreAll,
        )
        .unwrap();
    assert!(changed.is_empty());
    assert!(tracker.observe(&changed).is_empty());
    assert_eq!(tracker.watched(), 0);
    assert_eq!(store.open_with_pid().unwrap(), Vec::<SessionKey>::new());
}

#[test]
fn ends_are_process_exits_dated_after_the_newest_event() {
    let child = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let future = after(Timestamp::now(), 60_000_000);
    let changed = store
        .append_all(&[started("a", "a1", future, child.pid())])
        .unwrap();
    let ends = Tracker::ends(&changed);
    assert_eq!(ends.len(), 1);
    // Just after the newest event, so anything newer, such as a resume, outranks it.
    assert_eq!(ends[0].timestamp, after(future, 1));
    let EventBody::SessionEnded(body) = &ends[0].body else {
        panic!("not an end");
    };
    assert_eq!(body.reason.as_deref(), Some(PROCESS_EXITED_REASON));
    let state = store.append_all(&ends).unwrap().remove(0);
    assert_eq!(state.status(), Status::Ended);
    // Hard: a later event of the dead process does not reopen it, a newer start does.
    let state = store
        .append_all(&[turn("a", "a2", after(future, 120_000_000), child.pid())])
        .unwrap()
        .remove(0);
    assert_eq!(state.status(), Status::Ended);
    let state = store
        .append_all(&[started("a", "a3", after(future, 180_000_000), child.pid())])
        .unwrap()
        .remove(0);
    assert_eq!(state.status(), Status::Idle);
}

#[test]
fn only_claude_code_sessions_are_watched() {
    let child = Sleeper::start();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let now = Timestamp::now();
    let with_tool = |session: &str, tool: ReportingTool| SessionEvent {
        tool,
        ..started(session, &format!("{session}1"), now, child.pid())
    };
    let changed = store
        .append_all(&[
            with_tool(
                "other",
                ReportingTool::OtherAgent {
                    name: "Agent".to_owned(),
                },
            ),
            with_tool("unknown", ReportingTool::Unknown { process_name: None }),
        ])
        .unwrap();
    assert!(tracker.observe(&changed).is_empty());
    assert_eq!(tracker.watched(), 0);
    for state in &changed {
        assert!(!watchable(state));
        // Staleness covers them, as if they had no PID.
        let silent = Timestamp::from_micros(now.as_micros() + 2 * 24 * 3_600_000_000);
        assert!(crate::retention::is_stale(
            state,
            silent,
            std::time::Duration::from_hours(24)
        ));
    }

    let changed = store
        .append_all(&[with_tool("job", ReportingTool::ClaudeCodeBackgroundJob)])
        .unwrap();
    assert!(tracker.observe(&changed).is_empty());
    assert_eq!(tracker.watched(), 1);
    assert!(!crate::retention::is_stale(
        &changed[0],
        Timestamp::from_micros(now.as_micros() + 2 * 24 * 3_600_000_000),
        std::time::Duration::from_hours(24)
    ));
}

/// A root-owned process (another user's): its start time cannot be read, but it exists, so a
/// session on it is watched, never ended for the failed read. Read-only: nothing is done to it.
#[test]
fn a_process_that_cannot_be_read_is_watched_not_ended() {
    let Some(pid) = root_owned_process() else {
        // Running as root, or no such process found: nothing to test.
        return;
    };
    assert_eq!(LiveTable.started(pid), None);
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("root", "r1", Timestamp::now(), pid)],
    );
    assert!(gone.is_empty(), "ended a live process it could not read");
    assert_eq!(tracker.watched(), 1);
    // A resume of it is not ended either.
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("root", "r2", after(Timestamp::now(), 1), pid)],
    );
    assert!(gone.is_empty());
    // A second session on it is not held to a start time that cannot be read.
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started("root2", "s1", Timestamp::from_micros(1), pid)],
    );
    assert!(gone.is_empty());
    let mut on = tracker.exited(&[pid]);
    on.sort_by(|left, right| left.0.id.cmp(&right.0.id));
    assert_eq!(on, vec![(key("root"), pid), (key("root2"), pid)]);
}

/// A session whose recorded start time proves its process ran as this user, on a PID another
/// user's process now holds: the PID was reused, so the session is ended.
#[test]
fn a_recorded_session_on_a_pid_another_user_now_holds_is_ended() {
    let Some(pid) = root_owned_process() else {
        return;
    };
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker();
    let changed = store
        .append_all_with(
            &[started("a", "a1", Timestamp::now(), pid)],
            &mut Recording(Some(Timestamp::from_micros(1))),
        )
        .unwrap();
    assert_eq!(keys(&tracker.observe(&changed)), vec![key("a")]);
    assert_eq!(tracker.watched(), 0);

    // Joining it once it is watched for a session with nothing recorded: still ended.
    apply(
        &mut store,
        &mut tracker,
        &[started("b", "b1", Timestamp::now(), pid)],
    );
    assert_eq!(tracker.watched(), 1);
    let changed = store
        .append_all_with(
            &[started("c", "c1", Timestamp::now(), pid)],
            &mut Recording(Some(Timestamp::from_micros(1))),
        )
        .unwrap();
    assert_eq!(keys(&tracker.observe(&changed)), vec![key("c")]);
}

/// A long-lived system daemon of another user, root's, whose start time this user cannot read:
/// one `launchd` started at boot and keeps for the machine's uptime, never a short-lived root
/// process that could exit during the test. `None` when the tests run as root, or none is found.
fn root_owned_process() -> Option<u32> {
    const DAEMONS: [&str; 5] = ["logd", "configd", "notifyd", "syslogd", "fseventsd"];
    (2..5_000).find(|&pid| {
        nakama_proc::short_info(pid)
            .is_some_and(|info| info.parent == 1 && DAEMONS.contains(&info.name.as_str()))
            && nakama_proc::info(pid).is_none()
    })
}

#[test]
fn the_kernel_decides_that_a_process_is_gone() {
    // The table reads a start time for a PID no process has (a reaped child): the watch's
    // `ESRCH` still ends the session.
    let mut child = Sleeper::start();
    let started = Timestamp::from_micros(nakama_proc::info(child.pid()).unwrap().started_micros);
    child.reap();
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker_reading(
        &LivenessConfig::default(),
        Box::new(Fixed::new(vec![Some(started)])),
    );
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started_event("a", Timestamp::now(), child.pid())],
    );
    assert_eq!(gone, vec![key("a")]);
    assert_eq!(tracker.watched(), 0);
}

#[test]
fn a_pid_reused_between_the_read_and_the_watch_is_not_watched() {
    // The process read before the watch is not the one holding the PID after it: the watch is on
    // another process, so it is dropped and the session ended.
    let child = Sleeper::start();
    let started = Timestamp::from_micros(nakama_proc::info(child.pid()).unwrap().started_micros);
    let later = after(started, 1);
    let mut store = Store::open_in_memory().unwrap();
    let mut tracker = tracker_reading(
        &LivenessConfig::default(),
        Box::new(Fixed::new(vec![Some(started), Some(later)])),
    );
    let gone = apply(
        &mut store,
        &mut tracker,
        &[started_event("a", Timestamp::now(), child.pid())],
    );
    assert_eq!(gone, vec![key("a")]);
    assert_eq!(tracker.watched(), 0);
}

fn started_event(session: &str, at: Timestamp, pid: u32) -> SessionEvent {
    started(session, &format!("{session}1"), at, pid)
}

/// A process table that answers from a list, one read after another, repeating the last.
#[derive(Debug)]
struct Fixed(Vec<Option<Timestamp>>, AtomicUsize);

impl Fixed {
    fn new(reads: Vec<Option<Timestamp>>) -> Self {
        Self(reads, AtomicUsize::new(0))
    }
}

impl ProcessTable for Fixed {
    fn started(&self, _pid: u32) -> Option<Timestamp> {
        let read = self.1.fetch_add(1, Ordering::Relaxed);
        self.0
            .get(read)
            .or_else(|| self.0.last())
            .copied()
            .flatten()
    }
}

/// Records a fixed start time for every process, as the app's intake records the real one.
#[derive(Debug)]
struct Recording(Option<Timestamp>);

impl Intake for Recording {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn process_started(&mut self, _pid: u32, _seen_at: Timestamp) -> Option<Timestamp> {
        self.0
    }
}

/// Ignores every session by its folder.
#[derive(Debug)]
struct IgnoreAll;

impl Intake for IgnoreAll {
    fn ignores_folders(&self, _folders: &[&str]) -> bool {
        true
    }

    fn ignores_launcher(&self, _launcher: &Launcher) -> bool {
        true
    }
}
