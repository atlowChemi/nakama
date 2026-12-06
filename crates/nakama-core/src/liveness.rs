//! Liveness (ING-5, PRD 03 FR-14 and FR-15): a session ends when its agent process exits, even
//! when no hook says so.
//!
//! # What is watched
//!
//! Every open Claude Code session with a PID ([`watchable`]), by its process, not by session: in
//! the terminal one process hosts consecutive sessions (`/clear`), so its exit ends every session
//! still open on it; a session resumed by another process (Claude Desktop after a relaunch: the
//! same `session_id`, a new PID, probe ING-P1) moves to the new process, and the old one's exit no
//! longer ends it.
//!
//! Only Claude Code's PID (the helper's parent, `CLAUDE_PID`) is known to be the agent itself
//! (probe ING-P1). Another agent's or an unrecognized producer's PID may be a short-lived shell or
//! worker, whose exit says nothing about the session, so those sessions are not watched. Nor are
//! ended sessions, sessions with no PID, or PID 1 and below. Staleness ([`crate::retention`])
//! covers every session liveness does not watch, including one it could not watch (past
//! [`LivenessConfig::max_processes`], or a `kevent` failure): it treats them as having no PID.
//! Sessions the ignore list hides are never stored ([`crate::ignore`]), so they are never watched
//! either; one the list comes to hide is ended (softly) and so no longer watched.
//!
//! The kernel reports an exit through a kqueue (`EVFILT_PROC`, `NOTE_EXIT`): no polling and no
//! child processes. One dedicated thread waits on it ([`spawn`]).
//!
//! # The end
//!
//! An exit ends each session still open on the process with a synthetic `session.ended` of reason
//! [`PROCESS_EXITED_REASON`] ([`crate::retention::synthetic_end`]). It is stored and applied like
//! any event, through the ingest server's store thread as one of Nakama's own batches, so the
//! ignore list never drops it, and a rebuild reproduces it.
//!
//! The end is hard, like a hook's (PRD 03 FR-8): only `stale` and `ignored` ends are soft, since
//! they end sessions nobody could watch. It names the process that exited (the event's `pid`), so
//! a newer `session.started`, or any newer event of another process, revives it: that is how a
//! resume on a new PID comes back, even when its `session.started` never reached Nakama (it was
//! not running, or the hook was lost). The revived session is then watched on its new process.
//! Later events of the dead process change nothing.
//!
//! **Its date** is just after the session's newest event, not when the exit was seen: the exit
//! only says the process is gone by now, and the session did nothing after its newest event. So
//! the end never outranks something that happened before it was written: a resume whose
//! `session.started` was dated before the exit was handled (queued behind it, or sent while
//! Nakama was not running) still revives the session; and a hook's `SessionEnd`, which fires 0.3
//! to 2.4 s before the exit (probe ING-P1) but may arrive after it, is the newer end, so its more
//! specific reason (`clear`, `prompt_input_exit`) is the one kept.
//!
//! Each end is decided on the store thread, against the session as stored at that moment: only a
//! session that is still open and still on the exited PID is ended. So a hook's `SessionEnd` and
//! the exit end a session once in either order: after the hook's end the exit finds the session
//! Ended and writes nothing; after the exit's end, the hook's end only replaces the reason.
//!
//! **Accepted limit:** two live processes reporting the same session id (a session resumed in a
//! second terminal while the first still runs) are not both followed. The session is on the
//! process that sent its newest event; the other's exit does not end it, and that one's exit ends
//! it while the other still runs, until its next `session.started`.
//!
//! # The same process
//!
//! A PID is reused once its process exits, so a PID is only trusted for the process that sent the
//! session's events. When the store first sees a process, it records its start time with the
//! session ([`crate::reducer::Launch::started`], read through the [`crate::store::Intake`]); a
//! process now holding the PID that started at another time is another process. Without a recorded
//! start time (a session stored before this, or a store with no intake), a process that started
//! after the newest event carrying the PID cannot have sent it, give or take
//! [`CLOCK_STEP_TOLERANCE`] for the wall clock stepping back. Either way the session's process is
//! gone, and it is ended at once.
//!
//! Whether a process exists is the kernel's answer to the watch itself (`ESRCH`), never a failed
//! read: the start time of another user's process, root's included (an agent run with `sudo`),
//! cannot be read, so such a process is watched without the start-time check, and a session with
//! no recorded start time is never ended because its process could not be read. One with a
//! recorded start time is: that process could be read, so it ran as this user, and a PID now held
//! by another user's process has been reused.
//!
//! # Startup reconciliation
//!
//! Processes exit while Nakama is not running. At startup, the liveness thread lists every open
//! session with a PID and has the store thread check them, [`LivenessConfig::batch`] sessions per
//! job, in order with the batches producers send: each is watched if its process is alive and the
//! same, or ended. Between jobs it hands on any exit already reported, so a process watched early
//! in a long check still ends its session within a second. Claude Desktop starts a session's
//! process only when it is opened (probe ING-P1), so after a relaunch most Desktop sessions are
//! ended until they resume.
//!
//! # Never blocking ingest
//!
//! The store thread watches a new process with two process-table reads and one `kevent` call, a
//! few microseconds, and only for a PID it has not seen. Exits are handled in batches of up to
//! [`kqueue::WAIT_EVENTS`], and startup reconciliation in batches of [`LivenessConfig::batch`]
//! sessions, each waiting for the one before, so producers' batches go in between. Shutdown wakes
//! the thread, which stops after the job it is on.

#[cfg_attr(not(target_os = "macos"), path = "liveness/unsupported.rs")]
mod kqueue;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use nakama_schema::{ReportingTool, SessionEvent, SessionKey, Timestamp};

use crate::reducer::{SessionState, Status};
use crate::retention::synthetic_end;

use kqueue::{Kqueue, WatchError};

/// The `session.ended` reason of an end for a process that exited (or was gone at startup). A
/// hard end, like a hook's.
pub const PROCESS_EXITED_REASON: &str = "process_exited";

/// How far the wall clock may have stepped back between a process's start and an event it sent,
/// when no start time was recorded: a process that started later than this after the event is
/// another process.
pub const CLOCK_STEP_TOLERANCE: Duration = Duration::from_secs(5);

/// How much liveness watches and how much each step may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessConfig {
    /// Processes watched at once, at most. Default 4096.
    pub max_processes: usize,
    /// Sessions checked per job at startup. Default 64.
    pub batch: usize,
}

impl Default for LivenessConfig {
    fn default() -> Self {
        Self {
            max_processes: 4096,
            batch: 64,
        }
    }
}

/// Why liveness failed. What it committed before stays committed.
#[derive(Debug)]
pub enum LivenessError {
    /// The ingest server's store thread has stopped.
    Closed,
}

impl std::fmt::Display for LivenessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => write!(f, "the store thread has stopped"),
        }
    }
}

impl std::error::Error for LivenessError {}

/// Whether liveness watches `state` when it can (module docs): it is open, a Claude Code session
/// or background job, with a PID above 1. Staleness covers every other session.
#[must_use]
pub fn watchable(state: &SessionState) -> bool {
    state.status() != Status::Ended
        && watchable_process(state.facts().tool.get(), state.facts().pid.get().copied()).is_some()
}

/// `pid`, when it is a process liveness can watch: a Claude Code agent or background job's, and
/// not launchd's. Other agents report their hook's shell, new on every hook, and the helper
/// reports launchd, PID 1, when the agent exited before it looked.
#[must_use]
pub(crate) fn watchable_process(tool: Option<&ReportingTool>, pid: Option<u32>) -> Option<u32> {
    let agent = matches!(
        tool,
        Some(ReportingTool::ClaudeCode | ReportingTool::ClaudeCodeBackgroundJob)
    );
    pid.filter(|&pid| agent && pid > 1)
}

/// The [`watchable`] sessions liveness could not watch (past the cap, or the watch failed), which
/// staleness then covers. Shared by the store thread, which keeps it, the retention thread, and
/// readers that say whether a session's process is followed ([`crate::ingest::IngestServer::liveness`]).
#[derive(Debug, Default)]
pub struct Unwatched {
    keys: Mutex<HashSet<SessionKey>>,
    /// Whether liveness started: until it does, and when it cannot, it watches nothing.
    running: AtomicBool,
}

impl Unwatched {
    /// Whether liveness watches `state`: it runs, `state` is [`watchable`], and not one it failed
    /// to watch.
    pub fn watches(&self, state: &SessionState) -> bool {
        self.running.load(Ordering::Relaxed)
            && watchable(state)
            && !self.keys().contains(state.key())
    }

    fn set(&self, key: &SessionKey, unwatched: bool) {
        let mut keys = self.keys();
        if unwatched {
            keys.insert(key.clone());
        } else {
            keys.remove(key);
        }
    }

    fn keys(&self) -> std::sync::MutexGuard<'_, HashSet<SessionKey>> {
        // A panic while holding the lock leaves a set that is still whole.
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the liveness thread asks of the store thread. The ingest server's store thread implements
/// it: each call waits until the store thread has done it.
pub(crate) trait Jobs {
    /// The open sessions with a PID, as stored.
    fn open_with_pid(&mut self) -> Result<Vec<SessionKey>, LivenessError>;

    /// Checks `keys` as stored now ([`Tracker::observe`]), watching or ending each.
    fn reconcile(&mut self, keys: Vec<SessionKey>) -> Result<(), LivenessError>;

    /// Ends the sessions open on processes that exited ([`Tracker::exited`]).
    fn exited(&mut self, pids: Vec<u32>) -> Result<(), LivenessError>;
}

/// When processes started, as the process table says.
pub(crate) trait ProcessTable: Send {
    /// When process `pid` started: `None` when it does not exist or cannot be read (another
    /// user's, root's included). Never a reason to end a session by itself.
    fn started(&self, pid: u32) -> Option<Timestamp>;
}

/// The live process table, through [`nakama_proc`].
#[derive(Debug)]
pub(crate) struct LiveTable;

impl ProcessTable for LiveTable {
    fn started(&self, pid: u32) -> Option<Timestamp> {
        nakama_proc::info(pid).map(|info| Timestamp::from_micros(info.started_micros))
    }
}

/// The processes watched and the sessions on each: kept by the store thread, which sees every
/// session as it changes ([`Tracker::observe`]), and so knows which process each one is on.
pub(crate) struct Tracker {
    queue: Arc<Kqueue>,
    table: Box<dyn ProcessTable>,
    max_processes: usize,
    /// Watched processes by PID.
    processes: HashMap<u32, Process>,
    /// The PID each watched session is on.
    sessions: HashMap<SessionKey, u32>,
    /// The sessions it could not watch, for staleness.
    unwatched: Arc<Unwatched>,
    /// Whether the cap was logged, so a burst logs once.
    full_logged: bool,
}

impl std::fmt::Debug for Tracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tracker")
            .field("max_processes", &self.max_processes)
            .field("processes", &self.processes)
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

/// One watched process.
#[derive(Debug)]
struct Process {
    /// When it started; `None` when it could not be read (another user's).
    started: Option<Timestamp>,
    /// The open sessions on it.
    sessions: HashSet<SessionKey>,
}

/// What [`Tracker::follow`] decided for one session.
enum Follow {
    /// It is watched, or needs no watch.
    Kept,
    /// It should be watched but could not be: staleness covers it.
    Unwatched,
    /// Its process is gone: end it.
    Gone,
}

impl Tracker {
    /// Follows each of `states`, the newest state of sessions a commit changed: an open session
    /// liveness can watch ([`watchable`]) is watched on its process, any other is not. Returns the
    /// sessions whose process is already gone, which the caller ends ([`Tracker::ends`]).
    pub(crate) fn observe(&mut self, states: &[SessionState]) -> Vec<SessionState> {
        let mut gone = Vec::new();
        for state in states {
            let follow = self.follow(state);
            self.unwatched
                .set(state.key(), matches!(follow, Follow::Unwatched));
            if matches!(follow, Follow::Gone) {
                gone.push(state.clone());
            }
        }
        gone
    }

    /// Stops watching the processes in `pids`, which exited, and returns the sessions that were
    /// on them. The caller ends each that is still open and still on its PID ([`Tracker::ends`]).
    pub(crate) fn exited(&mut self, pids: &[u32]) -> Vec<(SessionKey, u32)> {
        let mut on = Vec::new();
        for &pid in pids {
            if let Some(process) = self.processes.remove(&pid) {
                for key in process.sessions {
                    self.sessions.remove(&key);
                    on.push((key, pid));
                }
            }
        }
        on
    }

    /// The synthetic ends of `states`, each dated just after its newest event and naming the
    /// process that exited, the session's PID (module docs).
    pub(crate) fn ends(states: &[SessionState]) -> Vec<SessionEvent> {
        states
            .iter()
            .map(|state| {
                // `synthetic_end` never dates an end before the session's newest event.
                let mut end =
                    synthetic_end(state, PROCESS_EXITED_REASON, Timestamp::from_micros(0));
                end.pid = state.facts().pid.get().copied();
                end
            })
            .collect()
    }

    /// How many processes are watched.
    #[cfg(test)]
    pub(crate) fn watched(&self) -> usize {
        self.processes.len()
    }

    fn follow(&mut self, state: &SessionState) -> Follow {
        let key = state.key();
        let target = watchable(state)
            .then(|| state.facts().pid.get().copied())
            .flatten();
        let before = self.sessions.get(key).copied();
        if before.is_some() && before == target {
            return Follow::Kept;
        }
        if let Some(pid) = before {
            self.detach(key, pid);
        }
        let Some(pid) = target else {
            return Follow::Kept;
        };
        let recorded = state
            .launch()
            .filter(|launch| launch.pid == pid)
            .and_then(|launch| launch.started);
        // The newest event that carried the PID: the process that sent it had started by then.
        let seen_at = state
            .facts()
            .pid
            .updated_at()
            .unwrap_or(Timestamp::from_micros(u64::MAX));
        if let Some(process) = self.processes.get_mut(&pid) {
            if !is_same(process.started, recorded, seen_at) {
                return Follow::Gone;
            }
            process.sessions.insert(key.clone());
            self.sessions.insert(key.clone(), pid);
            return Follow::Kept;
        }
        let started = self.table.started(pid);
        if !is_same(started, recorded, seen_at) {
            return Follow::Gone;
        }
        if self.processes.len() >= self.max_processes {
            if !self.full_logged {
                self.full_logged = true;
                tracing::warn!(
                    watched = self.processes.len(),
                    "liveness watches as many processes as it may; staleness covers newer ones"
                );
            }
            return Follow::Unwatched;
        }
        // The kernel says whether the process exists, for any user's process.
        match self.queue.watch(pid) {
            Ok(()) => {}
            Err(WatchError::Gone) => return Follow::Gone,
            Err(WatchError::Other(error)) => {
                tracing::warn!(%error, "watching a session's process failed; staleness covers it");
                return Follow::Unwatched;
            }
        }
        // The process could have exited, and its PID gone to another, between the read and the
        // watch: then the watch is on the wrong process.
        if let (Some(read), Some(now)) = (started, self.table.started(pid))
            && read != now
        {
            self.queue.forget(pid);
            return Follow::Gone;
        }
        self.processes.insert(
            pid,
            Process {
                started,
                sessions: HashSet::from([key.clone()]),
            },
        );
        self.sessions.insert(key.clone(), pid);
        self.full_logged = false;
        Follow::Kept
    }

    /// Takes `key` off process `pid`, and stops watching the process once no session is on it.
    fn detach(&mut self, key: &SessionKey, pid: u32) {
        self.sessions.remove(key);
        if let Some(process) = self.processes.get_mut(&pid) {
            process.sessions.remove(key);
            if process.sessions.is_empty() {
                self.processes.remove(&pid);
                self.queue.forget(pid);
            }
        }
    }
}

/// Whether a process that started at `started` can be the one a session recorded (`recorded`),
/// or, with nothing recorded, one that sent its event at `seen_at`.
///
/// A start time that could not be read (`None`, another user's process) is held against it only
/// when one was recorded: a recorded start time proves the session's process could be read, so it
/// ran as this user, and a process never changes user. With nothing recorded (an agent run with
/// `sudo`, whose start time was never readable), it is trusted.
fn is_same(started: Option<Timestamp>, recorded: Option<Timestamp>, seen_at: Timestamp) -> bool {
    let Some(started) = started else {
        return recorded.is_none();
    };
    match recorded {
        Some(recorded) => started == recorded,
        None => started.as_micros() <= seen_at.as_micros().saturating_add(tolerance_micros()),
    }
}

/// [`CLOCK_STEP_TOLERANCE`] in microseconds.
fn tolerance_micros() -> u64 {
    u64::try_from(CLOCK_STEP_TOLERANCE.as_micros()).unwrap_or(u64::MAX)
}

/// The two halves of liveness: the [`Tracker`] for the store thread and the [`Waiter`] for the
/// liveness thread, sharing one kqueue, and `unwatched`, the set of sessions it could not watch,
/// which from now on says liveness runs.
///
/// # Errors
///
/// When the kqueue cannot be created.
pub(crate) fn new(
    config: &LivenessConfig,
    table: Box<dyn ProcessTable>,
    unwatched: Arc<Unwatched>,
) -> std::io::Result<(Tracker, Waiter, Arc<Unwatched>)> {
    let queue = Arc::new(Kqueue::new()?);
    unwatched.running.store(true, Ordering::Relaxed);
    let tracker = Tracker {
        queue: Arc::clone(&queue),
        table,
        max_processes: config.max_processes.max(1),
        processes: HashMap::new(),
        sessions: HashMap::new(),
        unwatched: Arc::clone(&unwatched),
        full_logged: false,
    };
    let waiter = Waiter {
        queue,
        batch: config.batch.max(1),
    };
    Ok((tracker, waiter, unwatched))
}

/// The liveness thread's half: waits for exits on the shared kqueue.
#[derive(Debug)]
pub(crate) struct Waiter {
    queue: Arc<Kqueue>,
    batch: usize,
}

/// The running liveness thread.
#[derive(Debug)]
pub(crate) struct LivenessThread {
    stop: Arc<AtomicBool>,
    queue: Arc<Kqueue>,
    thread: Option<JoinHandle<()>>,
}

/// Starts the liveness thread: startup reconciliation through `jobs`, then each exit the kqueue
/// reports, until stopped.
///
/// # Errors
///
/// When the thread cannot be started.
pub(crate) fn spawn(
    waiter: Waiter,
    mut jobs: impl Jobs + Send + 'static,
) -> std::io::Result<LivenessThread> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let queue = Arc::clone(&waiter.queue);
    let thread = std::thread::Builder::new()
        .name("nakama-liveness".to_owned())
        .spawn(move || {
            let stopped = || stopping.load(Ordering::Relaxed);
            let ready = || waiter.queue.wait(Some(Duration::ZERO)).unwrap_or_default();
            if let Err(error) = reconcile(&mut jobs, waiter.batch, &stopped, &ready) {
                tracing::warn!(%error, "startup liveness check failed");
            }
            while !stopped() {
                let exited = match waiter.queue.wait(None) {
                    Ok(exited) => exited,
                    Err(error) => {
                        tracing::error!(%error, "waiting for process exits failed; liveness stops");
                        break;
                    }
                };
                if !exited.is_empty() && jobs.exited(exited).is_err() {
                    break;
                }
            }
        })?;
    Ok(LivenessThread {
        stop,
        queue,
        thread: Some(thread),
    })
}

/// Startup reconciliation (module docs): every open session with a PID, `batch` per job, until
/// done or `stopped`, handing on the exits `ready` reports between jobs.
fn reconcile(
    jobs: &mut impl Jobs,
    batch: usize,
    stopped: &dyn Fn() -> bool,
    ready: &dyn Fn() -> Vec<u32>,
) -> Result<(), LivenessError> {
    let keys = jobs.open_with_pid()?;
    let sessions = keys.len();
    for chunk in keys.chunks(batch) {
        if stopped() {
            return Ok(());
        }
        jobs.reconcile(chunk.to_vec())?;
        let exited = ready();
        if !exited.is_empty() {
            jobs.exited(exited)?;
        }
    }
    tracing::info!(sessions, "startup liveness check done");
    Ok(())
}

impl LivenessThread {
    /// Stops the thread after the job it is on, and waits for it. Blocks.
    pub(crate) fn stop(self) {
        drop(self);
    }
}

/// Dropping the thread's handle stops it too, so it never outlives the server: it holds a handle
/// to the store thread, which would otherwise never finish.
impl Drop for LivenessThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Err(error) = self.queue.wake() {
            tracing::error!(%error, "waking the liveness thread failed");
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the liveness thread panicked");
        }
    }
}

#[cfg(test)]
mod tests;
