//! The store thread: the one owner of the [`Store`], applying batches in arrival order, the
//! retention writes that must be ordered with them ([`crate::retention::Writer`]), when the user
//! saw a session ([`SeenWriter`]), and liveness: it follows each session's process as it commits,
//! and ends the sessions of processes that exit ([`crate::liveness`]).

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::JoinHandle;

use nakama_schema::{SessionEvent, SessionKey, Timestamp};
use tokio::sync::{mpsc, oneshot};

use super::Counters;
use crate::answered::{self, Reminders, Schedule};
use crate::liveness::{self, LivenessError, Tracker};
use crate::reducer::{SessionState, Status};
use crate::retention::{self, RetentionError};
use crate::store::{Intake, NoIntake, Store};

/// Batches waiting for the store. When the queue is full, connections wait to submit, which
/// slows producers down instead of growing memory.
const QUEUE_BATCHES: usize = 1024;

/// What the store thread calls after each committed batch that changed sessions.
pub(super) type OnChange = Box<dyn FnMut(Vec<SessionState>) + Send>;

/// What the store thread calls after deleting sessions (retention), with their keys.
pub(super) type OnRemoved = Box<dyn FnMut(Vec<SessionKey>) + Send>;

/// The callbacks the store thread reports through.
pub(super) struct Callbacks {
    pub(super) on_change: OnChange,
    pub(super) on_removed: Option<OnRemoved>,
}

/// What the store thread is asked to do.
enum Job {
    /// One batch's events, and where to report whether they were committed. `own` when Nakama
    /// made them (retention's synthetic ends): they skip the intake, so the ignore list never
    /// drops them.
    Batch {
        events: Vec<SessionEvent>,
        own: bool,
        done: oneshot::Sender<Result<(), ()>>,
    },
    /// Retention's final delete of ended sessions ([`Store::delete_ended_sessions`]), and where
    /// to report the sessions deleted.
    DeleteEnded {
        keys: Vec<SessionKey>,
        before: Timestamp,
        done: oneshot::Sender<Result<Vec<SessionKey>, ()>>,
    },
    /// Liveness: the open sessions with a PID, for startup reconciliation.
    OpenWithPid {
        done: oneshot::Sender<Result<Vec<SessionKey>, ()>>,
    },
    /// Liveness: checks these sessions' processes as stored now, watching or ending each.
    Reconcile {
        keys: Vec<SessionKey>,
        done: oneshot::Sender<()>,
    },
    /// Liveness: these processes exited; ends the sessions still open on them.
    Exited {
        pids: Vec<u32>,
        done: oneshot::Sender<()>,
    },
    /// The user saw a session ([`Store::mark_seen`]); reports whether that changed whether it is
    /// Unread.
    MarkSeen {
        key: SessionKey,
        at: Timestamp,
        done: oneshot::Sender<Result<bool, ()>>,
    },
    /// Writes the synthetic answers of these sessions due by `now` ([`crate::answered`]), and
    /// reports those left unanswered because prompts are not known to be reminded.
    Answer {
        keys: Vec<SessionKey>,
        now: Timestamp,
        done: oneshot::Sender<Vec<SessionKey>>,
    },
}

/// Answering permissions that got no reminder ([`crate::answered`]): the grace, whether prompts
/// are reminded, and where to send what is due.
#[derive(Debug)]
pub(super) struct Answering {
    pub(super) grace: std::time::Duration,
    pub(super) reminders: Reminders,
    pub(super) schedule: Schedule,
}

/// The store thread's queue, made before the thread starts, so a [`SeenWriter`] can be handed out
/// while the server is only bound.
#[derive(Debug)]
pub(super) struct Queue {
    sender: mpsc::Sender<Job>,
    jobs: mpsc::Receiver<Job>,
}

impl Queue {
    pub(super) fn new() -> Self {
        let (sender, jobs) = mpsc::channel::<Job>(QUEUE_BATCHES);
        Self { sender, jobs }
    }

    pub(super) fn seen_writer(&self) -> SeenWriter {
        SeenWriter {
            queue: self.sender.downgrade(),
        }
    }

    pub(super) fn event_writer(&self) -> EventWriter {
        EventWriter {
            queue: self.sender.downgrade(),
        }
    }
}

/// Writes Nakama's own events (such as a held permission's resolution, RPL-2) through the store
/// thread, in order with the batches, without waiting for them to be committed. Like
/// retention's synthetic ends, they skip the intake. A session they change is reported through
/// `on_change` like any other change.
///
/// It does not keep the store thread alive: once the server has shut down, nothing is written.
#[derive(Debug, Clone)]
pub struct EventWriter {
    queue: mpsc::WeakSender<Job>,
}

impl EventWriter {
    /// Queues `events` as one batch of Nakama's own. Never blocks: `false` when the queue is full
    /// or the server has stopped, and the events are dropped (the session's next event shows the
    /// same).
    #[must_use]
    pub fn write(&self, events: Vec<SessionEvent>) -> bool {
        let Some(queue) = self.queue.upgrade() else {
            return false;
        };
        // Nobody waits for the commit: the store thread ignores a dropped receiver.
        let (done, _) = oneshot::channel();
        queue
            .try_send(Job::Batch {
                events,
                own: true,
                done,
            })
            .is_ok()
    }
}

/// Records when the user saw a session (PRD 03 FR-18b: opened its conversation in Nakama, or
/// marked it read), through the store thread, in order with the batches. A session whose Unread
/// changed is reported through `on_change` like any other change.
///
/// It does not keep the store thread alive: once the server has shut down, every call fails with
/// [`MarkSeenError::Closed`]. Calls made while the server is bound but not yet running wait for
/// it to start.
#[derive(Debug, Clone)]
pub struct SeenWriter {
    queue: mpsc::WeakSender<Job>,
}

/// Why [`SeenWriter::mark_seen`] failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkSeenError {
    /// The store failed to save it. The store thread has logged why.
    Store,
    /// The server has stopped, or never started.
    Closed,
}

impl std::fmt::Display for MarkSeenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store => f.write_str("the store could not save it"),
            Self::Closed => f.write_str("the ingest server is not running"),
        }
    }
}

impl std::error::Error for MarkSeenError {}

impl SeenWriter {
    /// Records that the user saw session `key` at `at`, and waits until it is saved. Whether that
    /// changed whether the session is Unread, in which case `on_change` reports it: `false` when
    /// no such session is stored, it was seen at `at` or later already, or only the time it was
    /// seen moved.
    ///
    /// # Errors
    ///
    /// [`MarkSeenError::Closed`] once the server has stopped; [`MarkSeenError::Store`] when the
    /// store failed to save it.
    pub async fn mark_seen(&self, key: SessionKey, at: Timestamp) -> Result<bool, MarkSeenError> {
        let (done, saved) = oneshot::channel();
        // The strong handle lives only while the job is queued, so it never holds the store
        // thread open at shutdown.
        let queue = self.queue.upgrade().ok_or(MarkSeenError::Closed)?;
        queue
            .send(Job::MarkSeen { key, at, done })
            .await
            .map_err(|_| MarkSeenError::Closed)?;
        drop(queue);
        match saved.await {
            Ok(Ok(changed)) => Ok(changed),
            Ok(Err(())) => Err(MarkSeenError::Store),
            Err(_) => Err(MarkSeenError::Closed),
        }
    }
}

/// The running store thread.
#[derive(Debug)]
pub(super) struct Writer {
    handle: WriterHandle,
    thread: JoinHandle<()>,
}

/// Submits batches to the store thread. The thread stops once every handle is dropped and the
/// queue is empty.
#[derive(Debug, Clone)]
pub(super) struct WriterHandle {
    queue: mpsc::Sender<Job>,
}

/// Why a batch was not committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubmitError {
    /// The store failed to commit it. The store thread has logged why.
    Store,
    /// The store thread has stopped.
    Closed,
}

/// Starts the store thread, which owns `store`, and follows sessions' processes with `tracker`
/// when liveness is on.
pub(super) fn spawn(
    store: Store,
    intake: Box<dyn Intake + Send>,
    callbacks: Callbacks,
    counters: Arc<Counters>,
    tracker: Option<Tracker>,
    queue: Queue,
    answering: Option<Answering>,
) -> io::Result<Writer> {
    let Queue {
        sender: queue,
        mut jobs,
    } = queue;
    let mut thread = StoreThread {
        store,
        intake,
        callbacks,
        counters,
        tracker,
        answering,
    };
    let thread = std::thread::Builder::new()
        .name("nakama-ingest-store".to_owned())
        .spawn(move || {
            // Panics in `on_change` are caught below, so reaching this means the store itself
            // panicked. Say so at once: every later batch is lost until the app restarts.
            let run = panic::catch_unwind(AssertUnwindSafe(|| {
                thread.schedule_stored();
                thread.apply_all(&mut jobs);
            }));
            if let Err(payload) = run {
                tracing::error!(
                    panic = panic_message(payload.as_ref()),
                    "the store thread panicked: no more events will be stored until Nakama restarts"
                );
            }
        })?;
    Ok(Writer {
        handle: WriterHandle { queue },
        thread,
    })
}

/// What the store thread owns.
struct StoreThread {
    store: Store,
    intake: Box<dyn Intake + Send>,
    callbacks: Callbacks,
    counters: Arc<Counters>,
    tracker: Option<Tracker>,
    answering: Option<Answering>,
}

impl StoreThread {
    /// Applies queued jobs in order until every handle is dropped.
    fn apply_all(&mut self, jobs: &mut mpsc::Receiver<Job>) {
        while let Some(job) = jobs.blocking_recv() {
            match job {
                Job::Batch { events, own, done } => {
                    let result = self.apply_batch(&events, own);
                    // The connection may be gone (aborted at shutdown); the batch is committed
                    // anyway.
                    let _ = done.send(result);
                }
                Job::DeleteEnded { keys, before, done } => {
                    let _ = done.send(self.delete_ended(&keys, before));
                }
                Job::OpenWithPid { done } => {
                    let open = self.store.open_with_pid().map_err(|error| {
                        tracing::error!(%error, "listing open sessions for liveness failed");
                    });
                    let _ = done.send(open);
                }
                Job::Reconcile { keys, done } => {
                    self.reconcile(&keys);
                    let _ = done.send(());
                }
                Job::Exited { pids, done } => {
                    self.exited(&pids);
                    let _ = done.send(());
                }
                Job::MarkSeen { key, at, done } => {
                    let _ = done.send(self.mark_seen(&key, at));
                }
                Job::Answer { keys, now, done } => {
                    let _ = done.send(self.answer(&keys, now));
                }
            }
        }
    }

    /// Stores and applies one batch, then follows and reports the sessions it changed. Nakama's
    /// own events (`own`: synthetic ends) skip the intake, so the ignore list never drops them: a
    /// hidden session must still end, and be deleted in time.
    fn apply_batch(&mut self, events: &[SessionEvent], own: bool) -> Result<(), ()> {
        let intake: &mut dyn Intake = if own {
            &mut NoIntake
        } else {
            self.intake.as_mut()
        };
        match self.store.append_all_with(events, intake) {
            Ok(changed) => {
                Counters::bump(&self.counters.batches);
                Counters::add(
                    &self.counters.events,
                    u64::try_from(events.len()).unwrap_or(u64::MAX),
                );
                let gone = self
                    .tracker
                    .as_mut()
                    .map(|tracker| tracker.observe(&changed))
                    .unwrap_or_default();
                self.schedule(&changed);
                if !changed.is_empty() {
                    let sessions = changed.len();
                    let on_change = &mut self.callbacks.on_change;
                    notify(|| on_change(changed), sessions, &self.counters);
                }
                self.end(&gone);
                Ok(())
            }
            Err(error) => {
                Counters::bump(&self.counters.store_errors);
                tracing::error!(
                    %error,
                    events = events.len(),
                    "storing a batch failed: its events are lost"
                );
                Err(())
            }
        }
    }

    /// Records when the user saw a session, and reports it when that changed whether it is Unread.
    fn mark_seen(&mut self, key: &SessionKey, at: Timestamp) -> Result<bool, ()> {
        match self.store.mark_seen(key, at) {
            Ok(Some(state)) => {
                let on_change = &mut self.callbacks.on_change;
                notify(|| on_change(vec![state]), 1, &self.counters);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(error) => {
                tracing::error!(%error, "recording when a session was seen failed");
                Err(())
            }
        }
    }

    /// Sends the answering thread when each of `states` has a synthetic answer due, whether or
    /// not prompts are reminded yet: that is checked when the answer is written.
    fn schedule(&self, states: &[SessionState]) {
        let Some(answering) = &self.answering else {
            return;
        };
        for state in states {
            if let Some(at) = answered::due(state, answering.grace) {
                // Fails only once the answering thread is gone, at shutdown.
                let _ = answering
                    .schedule
                    .send(answered::Due::At(state.key().clone(), at));
            }
        }
    }

    /// At startup: schedules the stored sessions still waiting on a permission.
    fn schedule_stored(&self) {
        if self.answering.is_none() {
            return;
        }
        match self.store.sessions() {
            Ok(states) => {
                let waiting: Vec<SessionState> = states
                    .into_iter()
                    .filter(|state| state.status() == Status::NeedsYou)
                    .collect();
                self.schedule(&waiting);
            }
            Err(error) => tracing::warn!(%error, "reading the waiting sessions failed"),
        }
    }

    /// Writes the synthetic answers of `keys` due by `now`, as one of Nakama's own batches, while
    /// prompts are reminded. While they are not, writes nothing and returns the sessions that
    /// had an answer due, to try again.
    fn answer(&mut self, keys: &[SessionKey], now: Timestamp) -> Vec<SessionKey> {
        let Some(answering) = &self.answering else {
            return Vec::new();
        };
        let grace = answering.grace;
        let reminded = answering.reminders.on();
        let mut deferred = Vec::new();
        let mut events: Vec<SessionEvent> = Vec::new();
        for key in keys {
            let Some(state) = self
                .store
                .session(key)
                .inspect_err(|error| tracing::warn!(%error, "reading a session failed"))
                .ok()
                .flatten()
            else {
                continue;
            };
            let due = answered::answers(&state, now, grace);
            if due.is_empty() {
                continue;
            }
            if reminded {
                events.extend(due);
            } else {
                deferred.push(key.clone());
            }
        }
        if !events.is_empty() && self.apply_batch(&events, true).is_err() {
            tracing::warn!(
                events = events.len(),
                "closing answered permission prompts failed"
            );
        }
        deferred
    }

    /// Retention's final delete of ended sessions; reports the sessions deleted.
    fn delete_ended(
        &mut self,
        keys: &[SessionKey],
        before: Timestamp,
    ) -> Result<Vec<SessionKey>, ()> {
        match self.store.delete_ended_sessions(keys, before) {
            Ok(deleted) => {
                if !deleted.is_empty()
                    && let Some(on_removed) = &mut self.callbacks.on_removed
                {
                    let removed = deleted.clone();
                    notify(|| on_removed(removed), deleted.len(), &self.counters);
                }
                Ok(deleted)
            }
            Err(error) => {
                tracing::error!(%error, "deleting ended sessions failed");
                Err(())
            }
        }
    }

    /// Ends `states`, whose processes are gone, with a synthetic `session.ended` each, as one of
    /// Nakama's own batches.
    fn end(&mut self, states: &[SessionState]) {
        if self.tracker.is_none() || states.is_empty() {
            return;
        }
        let ends = Tracker::ends(states);
        // Ended sessions are not followed further, so this does not come back here.
        if self.apply_batch(&ends, true).is_err() {
            tracing::warn!(
                sessions = ends.len(),
                "ending sessions whose process exited failed"
            );
        }
    }

    /// Checks `keys` as stored now: watches each open session's process, or ends the session.
    fn reconcile(&mut self, keys: &[SessionKey]) {
        let Some(tracker) = &mut self.tracker else {
            return;
        };
        let states: Vec<SessionState> = keys
            .iter()
            .filter_map(|key| {
                self.store
                    .session(key)
                    .inspect_err(|error| tracing::warn!(%error, "reading a session failed"))
                    .ok()
                    .flatten()
            })
            .collect();
        let gone = tracker.observe(&states);
        self.end(&gone);
    }

    /// Ends each session still open on one of `pids`, which exited. A session that has ended, or
    /// moved to another process (a resume), since is left as it is.
    fn exited(&mut self, pids: &[u32]) {
        let Some(tracker) = &mut self.tracker else {
            return;
        };
        let on = tracker.exited(pids);
        let states: Vec<SessionState> = on
            .into_iter()
            .filter_map(|(key, pid)| {
                let state = self
                    .store
                    .session(&key)
                    .inspect_err(|error| tracing::warn!(%error, "reading a session failed"))
                    .ok()
                    .flatten()?;
                (state.status() != Status::Ended && state.facts().pid.get() == Some(&pid))
                    .then_some(state)
            })
            .collect();
        self.end(&states);
    }
}

/// Calls a callback (`on_change` or `on_removed`), catching a panic so the store thread, and
/// every later batch, survives it. What it reports is already committed either way.
///
/// Release builds abort on panic (`panic = "abort"`), so there a panic still ends the app; this
/// keeps debug builds and tests honest, and keeps a bug in the UI bridge from silently stopping
/// ingest.
fn notify(callback: impl FnOnce(), sessions: usize, counters: &Counters) {
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(callback)) {
        Counters::bump(&counters.on_change_panics);
        tracing::error!(
            panic = panic_message(payload.as_ref()),
            sessions,
            "a session callback panicked; what it reports is stored"
        );
    }
}

/// The message of a panic payload, when it is a string.
fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(not a string)")
}

impl Writer {
    pub(super) fn handle(&self) -> WriterHandle {
        self.handle.clone()
    }

    /// Drops this writer's own handle and waits for the thread to commit everything queued. The
    /// thread stops once the other handles are gone too. Blocks.
    pub(super) fn finish(self) {
        drop(self.handle);
        if self.thread.join().is_err() {
            tracing::error!("the store thread panicked");
        }
    }
}

impl WriterHandle {
    /// Queues one batch and waits until it is committed.
    pub(super) async fn submit(&self, events: Vec<SessionEvent>) -> Result<(), SubmitError> {
        let (done, committed) = oneshot::channel();
        self.queue
            .send(Job::Batch {
                events,
                own: false,
                done,
            })
            .await
            .map_err(|_| SubmitError::Closed)?;
        match committed.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(())) => Err(SubmitError::Store),
            Err(_) => Err(SubmitError::Closed),
        }
    }
}

/// Retention's writes, from its own thread: each waits until the store thread has done it.
impl retention::Writer for WriterHandle {
    fn append(&mut self, events: Vec<SessionEvent>) -> Result<(), RetentionError> {
        let (done, committed) = oneshot::channel();
        self.queue
            .blocking_send(Job::Batch {
                events,
                own: true,
                done,
            })
            .map_err(|_| RetentionError::Writer)?;
        match committed.blocking_recv() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(())) | Err(_) => Err(RetentionError::Writer),
        }
    }

    fn delete_ended(
        &mut self,
        keys: Vec<SessionKey>,
        before: Timestamp,
    ) -> Result<Vec<SessionKey>, RetentionError> {
        let (done, deleted) = oneshot::channel();
        self.queue
            .blocking_send(Job::DeleteEnded { keys, before, done })
            .map_err(|_| RetentionError::Writer)?;
        match deleted.blocking_recv() {
            Ok(Ok(deleted)) => Ok(deleted),
            Ok(Err(())) | Err(_) => Err(RetentionError::Writer),
        }
    }
}

/// The answering thread's jobs: each waits until the store thread has done it.
impl answered::Jobs for WriterHandle {
    fn answer(
        &mut self,
        keys: Vec<SessionKey>,
        now: Timestamp,
    ) -> Result<Vec<SessionKey>, answered::Closed> {
        let (done, answered) = oneshot::channel();
        self.queue
            .blocking_send(Job::Answer { keys, now, done })
            .map_err(|_| answered::Closed)?;
        answered.blocking_recv().map_err(|_| answered::Closed)
    }
}

/// Liveness's jobs, from its own thread: each waits until the store thread has done it.
impl liveness::Jobs for WriterHandle {
    fn open_with_pid(&mut self) -> Result<Vec<SessionKey>, LivenessError> {
        let (done, listed) = oneshot::channel();
        self.queue
            .blocking_send(Job::OpenWithPid { done })
            .map_err(|_| LivenessError::Closed)?;
        match listed.blocking_recv() {
            Ok(Ok(keys)) => Ok(keys),
            // Logged by the store thread; nothing to reconcile.
            Ok(Err(())) => Ok(Vec::new()),
            Err(_) => Err(LivenessError::Closed),
        }
    }

    fn reconcile(&mut self, keys: Vec<SessionKey>) -> Result<(), LivenessError> {
        let (done, checked) = oneshot::channel();
        self.queue
            .blocking_send(Job::Reconcile { keys, done })
            .map_err(|_| LivenessError::Closed)?;
        checked.blocking_recv().map_err(|_| LivenessError::Closed)
    }

    fn exited(&mut self, pids: Vec<u32>) -> Result<(), LivenessError> {
        let (done, ended) = oneshot::channel();
        self.queue
            .blocking_send(Job::Exited { pids, done })
            .map_err(|_| LivenessError::Closed)?;
        ended.blocking_recv().map_err(|_| LivenessError::Closed)
    }
}
