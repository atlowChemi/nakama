//! The store thread: the one owner of the [`Store`], applying batches in arrival order, and the
//! retention writes that must be ordered with them ([`crate::retention::Writer`]).

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::JoinHandle;

use nakama_schema::{SessionEvent, SessionKey, Timestamp};
use tokio::sync::{mpsc, oneshot};

use super::Counters;
use crate::reducer::SessionState;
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

/// Starts the store thread, which owns `store`.
pub(super) fn spawn(
    mut store: Store,
    mut intake: Box<dyn Intake + Send>,
    mut callbacks: Callbacks,
    counters: Arc<Counters>,
) -> io::Result<Writer> {
    let (queue, mut jobs) = mpsc::channel::<Job>(QUEUE_BATCHES);
    let thread = std::thread::Builder::new()
        .name("nakama-ingest-store".to_owned())
        .spawn(move || {
            // Panics in `on_change` are caught below, so reaching this means the store itself
            // panicked. Say so at once: every later batch is lost until the app restarts.
            let run = panic::catch_unwind(AssertUnwindSafe(|| {
                apply_all(
                    &mut jobs,
                    &mut store,
                    intake.as_mut(),
                    &mut callbacks,
                    &counters,
                );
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

/// Applies queued jobs in order until every handle is dropped.
fn apply_all(
    jobs: &mut mpsc::Receiver<Job>,
    store: &mut Store,
    intake: &mut dyn Intake,
    callbacks: &mut Callbacks,
    counters: &Counters,
) {
    while let Some(job) = jobs.blocking_recv() {
        match job {
            Job::Batch { events, own, done } => {
                // Nakama's own events (synthetic ends) are never ignored: a hidden session must
                // still end, and be deleted in time.
                let intake: &mut dyn Intake = if own { &mut NoIntake } else { &mut *intake };
                let result =
                    apply_batch(&events, store, intake, &mut callbacks.on_change, counters);
                // The connection may be gone (aborted at shutdown); the batch is committed anyway.
                let _ = done.send(result);
            }
            Job::DeleteEnded { keys, before, done } => {
                let result = match store.delete_ended_sessions(&keys, before) {
                    Ok(deleted) => {
                        if !deleted.is_empty()
                            && let Some(on_removed) = &mut callbacks.on_removed
                        {
                            let removed = deleted.clone();
                            notify(|| on_removed(removed), deleted.len(), counters);
                        }
                        Ok(deleted)
                    }
                    Err(error) => {
                        tracing::error!(%error, "deleting ended sessions failed");
                        Err(())
                    }
                };
                let _ = done.send(result);
            }
        }
    }
}

/// Stores and applies one batch, then reports the sessions it changed.
fn apply_batch(
    events: &[SessionEvent],
    store: &mut Store,
    intake: &mut dyn Intake,
    on_change: &mut OnChange,
    counters: &Counters,
) -> Result<(), ()> {
    match store.append_all_with(events, intake) {
        Ok(changed) => {
            Counters::bump(&counters.batches);
            Counters::add(
                &counters.events,
                u64::try_from(events.len()).unwrap_or(u64::MAX),
            );
            if !changed.is_empty() {
                let sessions = changed.len();
                notify(|| on_change(changed), sessions, counters);
            }
            Ok(())
        }
        Err(error) => {
            Counters::bump(&counters.store_errors);
            tracing::error!(
                %error,
                events = events.len(),
                "storing a batch failed: its events are lost"
            );
            Err(())
        }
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
