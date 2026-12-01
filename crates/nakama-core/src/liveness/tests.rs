//! Liveness unit tests: the kqueue on real child processes (never a process the test did not
//! start), and the tracker's bookkeeping against a store. The server end to end is in
//! `tests/ingest_liveness.rs`.

use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded, SessionEvent, SessionKey,
    SessionStarted, Source, Timestamp, TurnStarted,
};

use super::kqueue::{Kqueue, WatchError};
use super::{LivenessConfig, PROCESS_EXITED_REASON, Tracker};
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
    super::new(config, Arc::new(Timestamp::now))
        .expect("kqueue")
        .0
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
    // Nothing recorded: an event older than the process holding the PID was sent by another.
    let before = Timestamp::from_micros(start - 1);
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
    assert_eq!(
        tracker.exited(&[first.pid()]),
        vec![(key("a"), first.pid())]
    );
    assert!(tracker.exited(&[second.pid(), 1]).is_empty());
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
    let tracker = tracker();
    let future = after(Timestamp::now(), 60_000_000);
    let changed = store
        .append_all(&[started("a", "a1", future, child.pid())])
        .unwrap();
    let ends = tracker.ends(&changed);
    assert_eq!(ends.len(), 1);
    assert!(ends[0].timestamp > future);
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
