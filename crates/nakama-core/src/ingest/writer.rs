//! The store thread: the one owner of the [`Store`], applying batches in arrival order.

use std::io;
use std::sync::Arc;
use std::thread::JoinHandle;

use nakama_schema::SessionEvent;
use tokio::sync::{mpsc, oneshot};

use super::Counters;
use crate::reducer::SessionState;
use crate::store::Store;

/// Batches waiting for the store. When the queue is full, connections wait to submit, which
/// slows producers down instead of growing memory.
const QUEUE_BATCHES: usize = 1024;

/// What the store thread calls after each committed batch that changed sessions.
pub(super) type OnChange = Box<dyn FnMut(Vec<SessionState>) + Send>;

/// One batch's events, and where to report whether they were committed.
struct Job {
    events: Vec<SessionEvent>,
    done: oneshot::Sender<Result<(), ()>>,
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
    mut on_change: OnChange,
    counters: Arc<Counters>,
) -> io::Result<Writer> {
    let (queue, mut jobs) = mpsc::channel::<Job>(QUEUE_BATCHES);
    let thread = std::thread::Builder::new()
        .name("nakama-ingest-store".to_owned())
        .spawn(move || {
            while let Some(job) = jobs.blocking_recv() {
                let result = match store.append_all(&job.events) {
                    Ok(changed) => {
                        Counters::bump(&counters.batches);
                        Counters::add(
                            &counters.events,
                            u64::try_from(job.events.len()).unwrap_or(u64::MAX),
                        );
                        if !changed.is_empty() {
                            on_change(changed);
                        }
                        Ok(())
                    }
                    Err(error) => {
                        Counters::bump(&counters.store_errors);
                        tracing::error!(
                            %error,
                            events = job.events.len(),
                            "storing a batch failed: its events are lost"
                        );
                        Err(())
                    }
                };
                // The connection may be gone (aborted at shutdown); the batch is committed anyway.
                let _ = job.done.send(result);
            }
        })?;
    Ok(Writer {
        handle: WriterHandle { queue },
        thread,
    })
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
            .send(Job { events, done })
            .await
            .map_err(|_| SubmitError::Closed)?;
        match committed.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(())) => Err(SubmitError::Store),
            Err(_) => Err(SubmitError::Closed),
        }
    }
}
