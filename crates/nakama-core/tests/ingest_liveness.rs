//! Liveness end to end (ING-5, PRD 03 AC-5 and AC-6): a server with liveness on, producers'
//! events carrying the PIDs of child processes this test starts and kills. Never a process the
//! test did not start.

mod common;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nakama_core::ignore::{Ignore, IgnoreList};
use nakama_core::ingest::{IngestConfig, IngestServer};
use nakama_core::launcher::Launcher;
use nakama_core::liveness::{CLOCK_STEP_TOLERANCE, LivenessConfig, PROCESS_EXITED_REASON};
use nakama_core::reducer::{SessionState, Status};
use nakama_core::store::{Intake, Store};
use nakama_schema::framing::encode_batch;
use nakama_schema::{
    Batch, EventBody, Message, SessionEnded, SessionEvent, SessionStarted, Timestamp, TurnStarted,
};
use tempfile::TempDir;

use common::{event, key, send, start_server};

/// How long a test waits for something that should take milliseconds, before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// A child process that lives until killed, and is killed and reaped when dropped.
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

    /// When the process started, as the process table says.
    fn started(&self) -> Timestamp {
        Timestamp::from_micros(
            nakama_proc::info(self.pid())
                .expect("the child's info")
                .started_micros,
        )
    }

    fn kill(&mut self) {
        self.0.kill().expect("kill the child");
    }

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

fn liveness_config(dir: &Path) -> IngestConfig {
    let mut config = common::config(dir);
    config.liveness = Some(LivenessConfig::default());
    config
}

/// An event of `session` with `body`, from process `pid`, at `at`.
fn from(session: &str, id: &str, at: Timestamp, pid: Option<u32>, body: EventBody) -> SessionEvent {
    let mut event = event(session, id, at.as_micros());
    event.pid = pid;
    event.body = body;
    event
}

fn started(session: &str, id: &str, pid: u32) -> SessionEvent {
    from(
        session,
        id,
        Timestamp::now(),
        Some(pid),
        EventBody::SessionStarted(SessionStarted::default()),
    )
}

fn hook_end(session: &str, id: &str, at: Timestamp) -> SessionEvent {
    from(
        session,
        id,
        at,
        None,
        EventBody::SessionEnded(SessionEnded {
            reason: Some("other".to_owned()),
        }),
    )
}

fn line(events: Vec<SessionEvent>) -> Vec<u8> {
    encode_batch(&Batch::new(events.into_iter().map(Message::from).collect())).expect("encode")
}

/// A server whose changes arrive on a channel.
struct Server {
    running: common::Running,
    changes: mpsc::Receiver<SessionState>,
}

impl Server {
    fn start(config: &IngestConfig) -> Self {
        Self::start_bound(IngestServer::bind(config).expect("bind"), config)
    }

    fn start_bound(server: IngestServer, config: &IngestConfig) -> Self {
        let (sender, changes) = mpsc::channel();
        let sender = Mutex::new(sender);
        let running = start_server(server, config, move |changed| {
            for state in changed {
                let _ = sender.lock().unwrap().send(state.clone());
            }
        });
        Self { running, changes }
    }

    fn send(&self, events: Vec<SessionEvent>) {
        send(&self.running.socket, &line(events));
    }

    /// Waits for a change of `session` that `matches`; fails the test after [`PATIENCE`].
    fn wait_for(&self, session: &str, matches: impl Fn(&SessionState) -> bool) -> SessionState {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let state = self
                .changes
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no matching change of {session} in {PATIENCE:?}"));
            if state.key().id == session && matches(&state) {
                return state;
            }
        }
    }

    /// Every change that arrives within `quiet`.
    fn drain(&self, quiet: Duration) -> Vec<SessionState> {
        let mut seen = Vec::new();
        while let Ok(state) = self.changes.recv_timeout(quiet) {
            seen.push(state);
        }
        seen
    }

    /// Stops the server, failing the test if it takes longer than `limit`.
    fn stop_within(self, limit: Duration) {
        let (stopped, done) = mpsc::channel();
        let running = self.running;
        std::thread::spawn(move || {
            running.stop();
            let _ = stopped.send(());
        });
        done.recv_timeout(limit)
            .expect("the server did not stop in time");
    }
}

fn is_ended(state: &SessionState) -> bool {
    state.status() == Status::Ended
}

fn end_reason(state: &SessionState) -> Option<&str> {
    state.facts().end_reason.get().map(String::as_str)
}

fn stored(database: &Path, session: &str) -> Option<SessionState> {
    Store::open(database)
        .unwrap()
        .session(&key(session))
        .unwrap()
}

/// The ids of `session`'s stored `session.ended` events.
fn stored_ends(database: &Path, session: &str) -> Vec<String> {
    Store::open(database)
        .unwrap()
        .events(&key(session))
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.body, EventBody::SessionEnded(_)))
        .map(|event| event.id)
        .collect()
}

/// AC-5: killing a registered process ends its session within a second.
#[test]
fn a_killed_process_ends_its_session_within_a_second() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut child = Sleeper::start();
    server.send(vec![started("a", "a1", child.pid())]);
    // Followed before it is reported, so it is watched by now.
    server.wait_for("a", |state| !is_ended(state));

    let killed = Instant::now();
    child.kill();
    let state = server.wait_for("a", is_ended);
    let took = killed.elapsed();
    assert!(took < Duration::from_secs(1), "ended after {took:?}");
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    server.stop_within(PATIENCE);
    assert_eq!(stored_ends(&config.database_path, "a").len(), 1);
}

/// The terminal's `/clear`: two sessions on one process both end with it.
#[test]
fn every_session_on_a_process_ends_with_it() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut child = Sleeper::start();
    server.send(vec![started("a", "a1", child.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    // `a` was cleared: ended by its hook, `b` starts on the same process.
    server.send(vec![
        hook_end("a", "a2", Timestamp::now()),
        started("b", "b1", child.pid()),
    ]);
    server.wait_for("b", |state| !is_ended(state));
    server.send(vec![started("c", "c1", child.pid())]);
    server.wait_for("c", |state| !is_ended(state));

    child.kill();
    let mut ended: Vec<SessionState> = Vec::new();
    while ended.len() < 2 {
        let state = server
            .changes
            .recv_timeout(PATIENCE)
            .expect("both sessions end");
        assert!(is_ended(&state), "{state:?}");
        assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
        ended.push(state);
    }
    let mut ids: Vec<&str> = ended.iter().map(|state| state.key().id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["b", "c"]);
    server.stop_within(PATIENCE);
    // `a` keeps its hook's end, and only that one.
    assert_eq!(
        stored_ends(&config.database_path, "a"),
        vec!["a2".to_owned()]
    );
}

/// A resume onto a new process: the old process's exit leaves it open, the new one's ends it.
#[test]
fn a_resumed_session_ends_with_its_new_process() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut old = Sleeper::start();
    let mut new = Sleeper::start();
    server.send(vec![started("a", "a1", old.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    std::thread::sleep(Duration::from_millis(2));
    server.send(vec![started("a", "a2", new.pid())]);
    server.wait_for("a", |state| state.facts().pid.get() == Some(&new.pid()));

    old.kill();
    let quiet = server.drain(Duration::from_millis(500));
    assert!(
        quiet.iter().all(|state| !is_ended(state)),
        "the old process's exit ended the session: {quiet:?}"
    );
    new.kill();
    let state = server.wait_for("a", is_ended);
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    server.stop_within(PATIENCE);
}

/// The process exited after Nakama ended the session for it, and the session resumes on a new
/// process: the resume revives it, and the new process is watched.
#[test]
fn a_session_ended_by_its_exit_comes_back_on_resume() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut old = Sleeper::start();
    server.send(vec![started("a", "a1", old.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    old.kill();
    server.wait_for("a", is_ended);

    let mut new = Sleeper::start();
    server.send(vec![started("a", "a2", new.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    new.kill();
    server.wait_for("a", is_ended);
    server.stop_within(PATIENCE);
}

/// A prompt from process `pid`, at `at`: what a resumed Claude Code sends first when its
/// `SessionStart` never reached Nakama.
fn prompt(session: &str, id: &str, at: Timestamp, pid: u32) -> SessionEvent {
    from(
        session,
        id,
        at,
        Some(pid),
        EventBody::TurnStarted(TurnStarted::default()),
    )
}

/// Claude Desktop resumed the session on a new process, and its `session.started` was lost (the
/// hook failed, or Nakama was not running then): the new process's first event revives the
/// session, the new process is watched, and its exit ends the session again. The end names the
/// process that exited, and the dead process's own later events change nothing.
#[test]
fn a_resume_whose_session_start_was_missed_revives_on_its_next_event() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut old = Sleeper::start();
    server.send(vec![started("a", "a1", old.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    old.kill();
    server.wait_for("a", is_ended);
    old.reap();
    let ends = Store::open(&config.database_path)
        .unwrap()
        .events(&key("a"))
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.body, EventBody::SessionEnded(_)))
        .map(|event| event.pid)
        .collect::<Vec<_>>();
    assert_eq!(ends, [Some(old.pid())], "the end names the exited process");

    // A late event of the dead process does not revive the session.
    server.send(vec![prompt("a", "a2", Timestamp::now(), old.pid())]);
    let quiet = server.drain(Duration::from_millis(300));
    assert!(
        quiet.iter().all(is_ended),
        "the dead process revived it: {quiet:?}"
    );

    let mut new = Sleeper::start();
    server.send(vec![prompt("a", "a3", Timestamp::now(), new.pid())]);
    let state = server.wait_for("a", |state| !is_ended(state));
    assert_eq!(state.status(), Status::Working);
    assert_eq!(state.facts().pid.get(), Some(&new.pid()));
    new.kill();
    let state = server.wait_for("a", is_ended);
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    server.stop_within(PATIENCE);
}

/// The case as a database `STATE_FORMAT` 11 left it: an exit end that named no process, then
/// events of a new process that never sent `session.started`, stored as Ended. At startup the
/// store rebuilds the session, open on the new process, and the startup check watches it, so that
/// process's exit ends it.
#[test]
fn startup_watches_a_session_revived_from_an_unnamed_exit_end() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let new = Sleeper::start();
    let dead = Sleeper::start().pid();
    let then = Timestamp::from_micros(Timestamp::now().as_micros() - 2_000_000);
    let mut end = from(
        "a",
        "a2",
        Timestamp::from_micros(then.as_micros() + 1),
        None,
        EventBody::SessionEnded(SessionEnded {
            reason: Some(PROCESS_EXITED_REASON.to_owned()),
        }),
    );
    end.cwd = None;
    end.project_dir = None;
    {
        let mut store = Store::open(&config.database_path).unwrap();
        store
            .append_all(&[
                from("a", "a1", then, Some(dead), started_body()),
                end,
                prompt("a", "a3", Timestamp::now(), new.pid()),
                // Open on a process that is gone: the startup check ends it, in the same batch
                // as `a`, so its end says the check has looked at `a`.
                from("z", "z1", then, Some(dead), started_body()),
            ])
            .unwrap();
    }
    let conn = rusqlite::Connection::open(&config.database_path).unwrap();
    conn.execute_batch(
        "UPDATE meta SET value = 11 WHERE key = 'state_format';
         UPDATE sessions SET status = 'ended',
             state = json_set(json_remove(state, '$.marks.processes'), '$.status', 'ended')
         WHERE session_id = 'a';",
    )
    .unwrap();
    drop(conn);

    let server = Server::start(&config);
    server.wait_for("z", is_ended);
    assert!(
        !is_ended(&stored(&config.database_path, "a").unwrap()),
        "the startup check found the new process alive"
    );
    // Only the watch on the new process can end the session now.
    let mut new = new;
    new.kill();
    let state = server.wait_for("a", is_ended);
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    assert_eq!(
        stored_ends(&config.database_path, "a").len(),
        2,
        "the old end and the new process's"
    );
    server.stop_within(PATIENCE);
}

/// The hook's `SessionEnd` first, then the exit: one end, the hook's.
#[test]
fn the_hook_end_then_the_exit_ends_once() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut child = Sleeper::start();
    server.send(vec![started("a", "a1", child.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    server.send(vec![hook_end("a", "a2", Timestamp::now())]);
    server.wait_for("a", is_ended);
    child.kill();
    let after = server.drain(Duration::from_millis(500));
    assert!(
        after.is_empty(),
        "the exit changed the session again: {after:?}"
    );
    server.stop_within(PATIENCE);
    assert_eq!(
        stored_ends(&config.database_path, "a"),
        vec!["a2".to_owned()]
    );
    let state = stored(&config.database_path, "a").unwrap();
    assert_eq!(end_reason(&state), Some("other"));
}

/// The exit first, then the hook's `SessionEnd` (sent before the exit, arriving after): the
/// session ends once, Nakama writes one end, and the hook's more specific reason is kept.
#[test]
fn the_exit_then_the_hook_end_ends_once() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut child = Sleeper::start();
    server.send(vec![started("a", "a1", child.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    let hook_ran = Timestamp::now();
    child.kill();
    server.wait_for("a", is_ended);
    server.send(vec![hook_end("a", "a2", hook_ran)]);
    let after = server.drain(Duration::from_millis(500));
    assert!(
        after.iter().all(is_ended),
        "the session reopened: {after:?}"
    );
    server.stop_within(PATIENCE);
    let ends = stored_ends(&config.database_path, "a");
    let ours: Vec<_> = ends.iter().filter(|id| id.starts_with("nakama-")).collect();
    assert_eq!(ours.len(), 1, "{ends:?}");
    assert_eq!(ends.len(), 2, "{ends:?}");
    let state = stored(&config.database_path, "a").unwrap();
    assert!(is_ended(&state));
    assert_eq!(end_reason(&state), Some("other"));
}

/// A resume dated before Nakama handled the old process's exit (queued behind it, or sent while
/// the exit was in flight) still revives the session, and the new process is watched.
#[test]
fn a_resume_dated_before_the_exit_was_handled_revives_the_session() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let server = Server::start(&config);
    let mut old = Sleeper::start();
    let mut new = Sleeper::start();
    server.send(vec![started("a", "a1", old.pid())]);
    server.wait_for("a", |state| !is_ended(state));
    std::thread::sleep(Duration::from_millis(2));
    // The new process's `SessionStart`, timestamped now but delivered after the exit's end.
    let resumed_at = Timestamp::now();
    old.kill();
    server.wait_for("a", is_ended);
    server.send(vec![from(
        "a",
        "a2",
        resumed_at,
        Some(new.pid()),
        started_body(),
    )]);
    let state = server.wait_for("a", |state| state.facts().pid.get() == Some(&new.pid()));
    assert!(!is_ended(&state), "the resume did not revive the session");
    new.kill();
    let state = server.wait_for("a", is_ended);
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    server.stop_within(PATIENCE);
}

/// AC-5 holds during a long startup check: an exit is handed on between its jobs.
#[test]
fn an_exit_during_the_startup_check_ends_its_session_within_a_second() {
    const STORED: usize = 3_000;
    let dir = TempDir::new().unwrap();
    let mut config = liveness_config(dir.path());
    let mut gone = Sleeper::start();
    {
        let mut store = Store::open(&config.database_path).unwrap();
        let now = Timestamp::now();
        let events: Vec<SessionEvent> = (0..STORED)
            .map(|n| {
                from(
                    &format!("s{n}"),
                    &format!("e{n}"),
                    now,
                    Some(gone.pid()),
                    started_body(),
                )
            })
            .collect();
        store.append_all(&events).unwrap();
    }
    gone.reap();
    // One session per job: the check ends each stored session in a job of its own.
    config.liveness = Some(LivenessConfig {
        batch: 1,
        ..LivenessConfig::default()
    });
    let server = Server::start(&config);
    let mut live = Sleeper::start();
    server.send(vec![started("live", "l1", live.pid())]);
    let mut checked = 0;
    loop {
        let state = server.changes.recv_timeout(PATIENCE).expect("a change");
        if state.key().id == "live" {
            break;
        }
        checked += 1;
    }
    let killed = Instant::now();
    live.kill();
    loop {
        let state = server.changes.recv_timeout(PATIENCE).expect("a change");
        if state.key().id == "live" {
            assert!(is_ended(&state));
            break;
        }
        checked += 1;
    }
    let took = killed.elapsed();
    assert!(
        checked < STORED,
        "the startup check finished first ({checked}); the test proves nothing"
    );
    assert!(took < Duration::from_secs(1), "ended after {took:?}");
    server.stop_within(PATIENCE);
}

/// An ignored session's events are never stored, so its process is never watched: its exit
/// changes nothing and writes nothing.
#[test]
fn an_ignored_session_is_never_watched() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let ignore = Arc::new(Ignore::in_memory(None));
    ignore
        .set(&IgnoreList {
            folders: vec!["/ignored/".to_owned()],
            launchers: Vec::new(),
        })
        .unwrap();
    let server = IngestServer::bind(&config).unwrap().with_ignore(ignore);
    let server = Server::start_bound(server, &config);
    let mut hidden = Sleeper::start();
    let mut shown = Sleeper::start();
    let mut event = started("hidden", "h1", hidden.pid());
    event.project_dir = Some("/ignored".to_owned());
    event.cwd = Some("/ignored".to_owned());
    server.send(vec![event]);
    // A visible session after it: once it is reported, the hidden one's batch was handled.
    server.send(vec![started("shown", "s1", shown.pid())]);
    server.wait_for("shown", |state| !is_ended(state));
    hidden.kill();
    let after = server.drain(Duration::from_millis(500));
    assert!(after.is_empty(), "{after:?}");
    shown.kill();
    server.wait_for("shown", is_ended);
    server.stop_within(PATIENCE);
    assert_eq!(stored(&config.database_path, "hidden"), None);
}

/// AC-6 and startup reconciliation: sessions stored while Nakama was not running, checked when it
/// starts. A process that is gone, a PID another process now holds (by its recorded start time,
/// or with none recorded, by when it started), and one that is alive and the same.
#[test]
fn startup_ends_sessions_whose_process_is_gone_or_reused() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let mut dead = Sleeper::start();
    let mut alive = Sleeper::start();
    let mut recorded = Sleeper::start();
    let reused = Sleeper::start();
    let other = Sleeper::start();
    {
        let mut store = Store::open(&config.database_path).unwrap();
        let now = Timestamp::now();
        store
            .append_all(&[
                from("dead", "d1", now, Some(dead.pid()), started_body()),
                from("alive", "a1", now, Some(alive.pid()), started_body()),
                // Sent before the process now holding the PID started, by more than the clock may step
                // back: by another process.
                from(
                    "reused-unrecorded",
                    "u1",
                    Timestamp::from_micros(
                        reused.started().as_micros()
                            - u64::try_from(CLOCK_STEP_TOLERANCE.as_micros()).unwrap()
                            - 1,
                    ),
                    Some(reused.pid()),
                    started_body(),
                ),
                // Ended already: never looked at.
                from("over", "o1", now, Some(dead.pid()), started_body()),
                hook_end("over", "o2", now),
                // No PID: staleness's, not liveness's.
                from("no-pid", "n1", now, None, started_body()),
            ])
            .unwrap();
        // Recorded with the start time of the process that sent it.
        store
            .append_all_with(
                &[from(
                    "recorded",
                    "r1",
                    now,
                    Some(recorded.pid()),
                    started_body(),
                )],
                &mut Recording(Some(recorded.started())),
            )
            .unwrap();
        // Recorded with another start time: the PID was reused since.
        store
            .append_all_with(
                &[from(
                    "reused-recorded",
                    "x1",
                    now,
                    Some(other.pid()),
                    started_body(),
                )],
                &mut Recording(Some(Timestamp::from_micros(
                    other.started().as_micros() + 1,
                ))),
            )
            .unwrap();
    }
    dead.reap();

    let server = Server::start(&config);
    let mut ended: Vec<String> = Vec::new();
    while ended.len() < 3 {
        let state = server
            .changes
            .recv_timeout(PATIENCE)
            .expect("startup reconciliation ended too few sessions");
        assert!(is_ended(&state), "{state:?}");
        assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
        ended.push(state.key().id.clone());
    }
    ended.sort();
    assert_eq!(ended, ["dead", "reused-recorded", "reused-unrecorded"]);
    let more = server.drain(Duration::from_millis(300));
    assert!(more.is_empty(), "{more:?}");

    // The live ones are watched now.
    alive.kill();
    assert_eq!(
        end_reason(&server.wait_for("alive", is_ended)),
        Some(PROCESS_EXITED_REASON)
    );
    recorded.kill();
    server.wait_for("recorded", is_ended);
    server.stop_within(PATIENCE);
    assert!(!is_ended(&stored(&config.database_path, "no-pid").unwrap()));
    assert_eq!(
        stored_ends(&config.database_path, "over"),
        vec!["o2".to_owned()]
    );
}

/// At startup, a session whose recorded start time proves its process ran as this user, on a PID
/// another user's process now holds, is ended; one with nothing recorded on the same process (an
/// agent run with `sudo`) is not. Read-only: nothing is done to that process.
#[test]
fn startup_ends_a_recorded_session_on_a_pid_another_user_now_holds() {
    let Some(pid) = root_owned_process() else {
        // Running as root, or no such process found: nothing to test.
        return;
    };
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    {
        let mut store = Store::open(&config.database_path).unwrap();
        let now = Timestamp::now();
        store
            .append_all_with(
                &[from("recorded", "r1", now, Some(pid), started_body())],
                &mut Recording(Some(Timestamp::from_micros(1))),
            )
            .unwrap();
        store
            .append_all(&[from("sudo", "s1", now, Some(pid), started_body())])
            .unwrap();
    }
    let server = Server::start(&config);
    let state = server.wait_for("recorded", is_ended);
    assert_eq!(end_reason(&state), Some(PROCESS_EXITED_REASON));
    let more = server.drain(Duration::from_millis(300));
    assert!(more.is_empty(), "{more:?}");
    server.stop_within(PATIENCE);
    assert!(!is_ended(&stored(&config.database_path, "sudo").unwrap()));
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

/// Shutdown with watched processes, and in the middle of a long startup check, is prompt.
#[test]
fn shutdown_is_bounded_while_watching_and_reconciling() {
    let dir = TempDir::new().unwrap();
    let config = liveness_config(dir.path());
    let children: Vec<Sleeper> = (0..8).map(|_| Sleeper::start()).collect();
    {
        let mut store = Store::open(&config.database_path).unwrap();
        let now = Timestamp::now();
        // Many sessions on a few live processes: the startup check takes many jobs.
        let events: Vec<SessionEvent> = (0..5_000)
            .map(|n| {
                let child = &children[n % children.len()];
                from(
                    &format!("s{n}"),
                    &format!("e{n}"),
                    now,
                    Some(child.pid()),
                    started_body(),
                )
            })
            .collect();
        store.append_all(&events).unwrap();
    }
    let mut config = config;
    config.liveness = Some(LivenessConfig {
        batch: 1,
        ..LivenessConfig::default()
    });
    let server = Server::start(&config);
    let begun = Instant::now();
    server.stop_within(Duration::from_secs(5));
    assert!(begun.elapsed() < Duration::from_secs(5));

    // And with every process watched.
    config.liveness = Some(LivenessConfig::default());
    let server = Server::start(&config);
    let live = Sleeper::start();
    server.send(vec![started("probe", "p1", live.pid())]);
    server.wait_for("probe", |state| !is_ended(state));
    server.stop_within(Duration::from_secs(5));
    drop(children);
}

/// A producer's batches go on while the startup check runs: it never holds the store for long.
#[test]
fn the_startup_check_never_blocks_ingest_for_long() {
    let dir = TempDir::new().unwrap();
    let mut config = liveness_config(dir.path());
    let child = Sleeper::start();
    {
        let mut store = Store::open(&config.database_path).unwrap();
        let now = Timestamp::now();
        let events: Vec<SessionEvent> = (0..5_000)
            .map(|n| {
                from(
                    &format!("s{n}"),
                    &format!("e{n}"),
                    now,
                    Some(child.pid()),
                    started_body(),
                )
            })
            .collect();
        store.append_all(&events).unwrap();
    }
    config.liveness = Some(LivenessConfig::default());
    let server = Server::start(&config);
    let mut worst = Duration::ZERO;
    for n in 0..20 {
        let begun = Instant::now();
        let session = format!("live{n}");
        server.send(vec![started(&session, &format!("l{n}"), child.pid())]);
        server.wait_for(&session, |_| true);
        worst = worst.max(begun.elapsed());
    }
    // A loose bound for a loaded machine: each job is 64 sessions, a few milliseconds.
    assert!(worst < Duration::from_secs(1), "{worst:?}");
    server.stop_within(PATIENCE);
}

fn started_body() -> EventBody {
    EventBody::SessionStarted(SessionStarted::default())
}

/// Records a fixed start time for every process, as the app's intake records the real one.
#[derive(Debug)]
struct Recording(Option<Timestamp>);

impl Intake for Recording {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn launcher(&mut self, _pid: u32, _seen_at: Timestamp) -> Option<Launcher> {
        None
    }

    fn process_started(&mut self, _pid: u32, _seen_at: Timestamp) -> Option<Timestamp> {
        self.0
    }
}
