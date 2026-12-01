//! Liveness (ING-5, PRD 03 FR-14 and FR-15): a session ends when its agent process exits, even
//! when no hook says so.
//!
//! # What is watched
//!
//! Every open session with a PID, by its process, not by session: in the terminal one process
//! hosts consecutive sessions (`/clear`), so its exit ends every session still open on it; a
//! session resumed by another process (Claude Desktop after a relaunch: the same `session_id`, a
//! new PID, probe ING-P1) moves to the new process, and the old one's exit no longer ends it.
//! An ended session, or one with no PID, is not watched: staleness covers sessions with no PID
//! ([`crate::retention`]), and staleness never ends a session that has one. Sessions the ignore
//! list hides are never stored ([`crate::ignore`]), so they are never watched either; one the list
//! comes to hide is ended (softly) and so no longer watched.
//!
//! The kernel reports an exit through a kqueue (`EVFILT_PROC`, `NOTE_EXIT`): no polling and no
//! child processes. One dedicated thread waits on it ([`spawn`]). At most
//! [`LivenessConfig::max_processes`] processes are watched at once; past that, a new process is not
//! watched (and logged), and its sessions end only when a hook ends them.
//!
//! # The end
//!
//! An exit ends each session still open on the process with a synthetic `session.ended` of reason
//! [`PROCESS_EXITED_REASON`] ([`crate::retention::synthetic_end`]), dated when the exit was seen.
//! It is stored and applied like any event, through the ingest server's store thread as one of
//! Nakama's own batches, so the ignore list never drops it, and a rebuild reproduces it.
//!
//! The end is hard, like a hook's (PRD 03 FR-8): only `stale` and `ignored` ends are soft, since
//! they end sessions nobody could watch. A newer `session.started` still revives it, which is how
//! a resume on a new PID comes back. Later events of the dead process change nothing.
//!
//! Each end is decided on the store thread, against the session as stored at that moment: only a
//! session that is still open and still on the exited PID is ended. So a hook's `SessionEnd` and
//! the exit, which the probe saw 0.3 to 2.4 s apart, end a session once in either order: after the
//! hook's end the exit finds the session Ended and writes nothing; after the exit's end, the hook's
//! older end changes nothing. A resume that lands between the exit and its end is not undone.
//!
//! # The same process
//!
//! A PID is reused once its process exits, so a PID is only trusted for the process that sent the
//! session's events. When the store first sees a process, it records its start time with the
//! session ([`crate::reducer::Launch::started`], read through the [`crate::store::Intake`]); a
//! process now holding the PID that started at another time is another process. Without a recorded
//! start time (a session stored before this, or a store with no intake), a process that started
//! after the newest event carrying the PID cannot have sent it. Either way the session's process is
//! gone, and it is ended at once. A process Nakama cannot read is gone too: the agent runs as the
//! same user, so a PID now held by another user's process has been reused.
//!
//! # Startup reconciliation
//!
//! Processes exit while Nakama is not running. At startup, the liveness thread lists every open
//! session with a PID and has the store thread check them, [`LivenessConfig::batch`] sessions per
//! job, in order with the batches producers send: each is watched if its process is alive and the
//! same, or ended. Claude Desktop starts a session's process only when it is opened (probe
//! ING-P1), so after a relaunch most Desktop sessions are ended until they resume.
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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use nakama_schema::{SessionEvent, SessionKey, Timestamp};

use crate::reducer::{SessionState, Status};
use crate::retention::{Clock, synthetic_end};

use kqueue::{Kqueue, WatchError};

/// The `session.ended` reason of an end for a process that exited (or was gone at startup). A
/// hard end, like a hook's.
pub const PROCESS_EXITED_REASON: &str = "process_exited";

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

/// The processes watched and the sessions on each: kept by the store thread, which sees every
/// session as it changes ([`Tracker::observe`]), and so knows which process each one is on.
pub(crate) struct Tracker {
    queue: Arc<Kqueue>,
    max_processes: usize,
    /// Watched processes by PID.
    processes: HashMap<u32, Process>,
    /// The PID each watched session is on.
    sessions: HashMap<SessionKey, u32>,
    /// Whether the cap was logged, so a burst logs once.
    full_logged: bool,
    clock: Clock,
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
    /// When it started.
    started: Timestamp,
    /// The open sessions on it.
    sessions: HashSet<SessionKey>,
}

/// What [`Tracker::follow`] decided for one session.
enum Follow {
    /// It is watched, or needs no watch.
    Kept,
    /// Its process is gone: end it.
    Gone,
}

impl Tracker {
    /// Follows each of `states`, the newest state of sessions a commit changed: an open session
    /// with a PID is watched on that process, any other is not. Returns the sessions whose process
    /// is already gone, which the caller ends ([`Tracker::ends`]).
    pub(crate) fn observe(&mut self, states: &[SessionState]) -> Vec<SessionState> {
        states
            .iter()
            .filter(|state| matches!(self.follow(state), Follow::Gone))
            .cloned()
            .collect()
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

    /// The synthetic ends of `states`, dated now: each must be open, on the PID its process had.
    pub(crate) fn ends(&self, states: &[SessionState]) -> Vec<SessionEvent> {
        let now = (self.clock)();
        states
            .iter()
            .map(|state| synthetic_end(state, PROCESS_EXITED_REASON, now))
            .collect()
    }

    /// How many processes are watched.
    #[cfg(test)]
    pub(crate) fn watched(&self) -> usize {
        self.processes.len()
    }

    fn follow(&mut self, state: &SessionState) -> Follow {
        let key = state.key();
        let target = (state.status() != Status::Ended)
            .then(|| state.facts().pid.get().copied())
            .flatten()
            // Never `launchd` or the kernel.
            .filter(|&pid| pid > 1);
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
        let Some(started) = same_process(pid, recorded, seen_at) else {
            return Follow::Gone;
        };
        if self.processes.len() >= self.max_processes {
            if !self.full_logged {
                self.full_logged = true;
                tracing::warn!(
                    watched = self.processes.len(),
                    "liveness watches as many processes as it may; newer ones end only by their hooks"
                );
            }
            return Follow::Kept;
        }
        match self.queue.watch(pid) {
            Ok(()) => {}
            Err(WatchError::Gone) => return Follow::Gone,
            Err(WatchError::Other(error)) => {
                tracing::warn!(%error, "watching a session's process failed");
                return Follow::Kept;
            }
        }
        // The process could have exited, and its PID gone to another, between the read and the
        // watch: then the watch is on the wrong process.
        if started_at(pid) != Some(started) {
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

/// When process `pid` started, if it is the one a session recorded (started at `recorded`), or,
/// with nothing recorded, one that could have sent an event at `seen_at`. `None` when the process
/// is gone or another holds the PID.
fn same_process(pid: u32, recorded: Option<Timestamp>, seen_at: Timestamp) -> Option<Timestamp> {
    let started = started_at(pid)?;
    is_same(started, recorded, seen_at).then_some(started)
}

/// Whether a process that started at `started` is the one a session recorded (`recorded`), or,
/// with nothing recorded, one that could have sent its event at `seen_at`.
fn is_same(started: Timestamp, recorded: Option<Timestamp>, seen_at: Timestamp) -> bool {
    match recorded {
        Some(recorded) => started == recorded,
        None => started <= seen_at,
    }
}

/// When process `pid` started: `None` when it does not exist, or is not the user's own.
fn started_at(pid: u32) -> Option<Timestamp> {
    nakama_proc::info(pid).map(|info| Timestamp::from_micros(info.started_micros))
}

/// The two halves of liveness: the [`Tracker`] for the store thread and the [`Waiter`] for the
/// liveness thread, sharing one kqueue.
///
/// # Errors
///
/// When the kqueue cannot be created.
pub(crate) fn new(config: &LivenessConfig, clock: Clock) -> std::io::Result<(Tracker, Waiter)> {
    let queue = Arc::new(Kqueue::new()?);
    let tracker = Tracker {
        queue: Arc::clone(&queue),
        max_processes: config.max_processes.max(1),
        processes: HashMap::new(),
        sessions: HashMap::new(),
        full_logged: false,
        clock,
    };
    let waiter = Waiter {
        queue,
        batch: config.batch.max(1),
    };
    Ok((tracker, waiter))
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
            if let Err(error) = reconcile(&mut jobs, waiter.batch, &stopped) {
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
/// done or `stopped`.
fn reconcile(
    jobs: &mut impl Jobs,
    batch: usize,
    stopped: &dyn Fn() -> bool,
) -> Result<(), LivenessError> {
    let keys = jobs.open_with_pid()?;
    let sessions = keys.len();
    for chunk in keys.chunks(batch) {
        if stopped() {
            return Ok(());
        }
        jobs.reconcile(chunk.to_vec())?;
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
