//! Retention and staleness (ING-6, PRD 03 FR-7 and FR-16, spec question Q32).
//!
//! A pass ([`run_pass`]) applies four rules, in this order:
//!
//! 0. **Ignored sessions.** With an ignore list ([`spawn`]), every open session the list now hides
//!    by its project folder or launcher is ended first ([`end_ignored`], reason
//!    [`IGNORED_REASON`]): its later events are dropped, so it would otherwise stay as it was. The
//!    end is soft, so the session's next event revives it if the entry is removed. A change to the
//!    list wakes the thread for a pass at once.
//!
//! 1. **Staleness.** A session that is not Ended, that liveness does not watch, and that has had
//!    no event for [`RetentionConfig::stale_after`] is ended with a synthetic `session.ended`
//!    (reason [`STALE_REASON`]), stored and applied like any event, so a rebuild reproduces it.
//!    Liveness (ING-5) watches Claude Code sessions with a PID ([`crate::liveness::watchable`])
//!    and ends each when its process exits: liveness decides that a process is gone, staleness
//!    covers the sessions nothing watches (no PID, another agent's PID, or one liveness could not
//!    watch), as if they had no PID. Both end a session the same way ([`synthetic_end`]). A stale end is soft: any
//!    newer event revives the session (spec question Q49), so a session that was only quiet is
//!    never kept Ended, nor deleted, while it works.
//! 2. **Ended sessions** are deleted [`RetentionConfig::ended_sessions`] after Nakama stored their
//!    end: their events in batches first (none once an event resumed the session), then the row
//!    and its host session index rows. A producer's clock never shortens this.
//! 3. **Events** older than [`RetentionConfig::events`] are deleted by age, in batches, aged by
//!    their timestamp but never by one later than when they were stored, so an event dated in the
//!    future still ages out. Their sessions keep the facts set once as plain columns, and are
//!    marked so a rebuild starts them from those ([`crate::store`]).
//! 4. **Vacuum.** Freed pages go back to the file system with `PRAGMA incremental_vacuum`, at most
//!    [`RetentionConfig::vacuum_pages`] per step and [`RetentionConfig::vacuum_steps`] steps per
//!    pass; the next pass goes on where this one stopped.
//!
//! # Never blocking ingest
//!
//! A pass runs on a thread of its own ([`spawn`]), with a database connection of its own. Every
//! delete is a batch of at most [`RetentionConfig::batch`] rows in its own short transaction,
//! followed by a [`RetentionConfig::pause`], so the ingest server's writer waits at most one batch
//! for the lock, and reads (WAL) never wait. The two writes that change what the app shows go
//! through the ingest server's own store thread ([`Writer`]), in order with the batches it
//! commits: the synthetic `session.ended` events, and the final delete of each ended session,
//! after which the server reports the deleted sessions so the app can forget them.
//!
//! Time comes from the caller (`now`), so every rule is tested with a fake clock.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded, SessionEvent, SessionKey, Timestamp,
};

use crate::ignore::{Ignore, Matcher};
use crate::liveness::{Unwatched, watchable};
use crate::reducer::{SessionState, Status};
use crate::store::{Store, StoreError};

pub use crate::reducer::{IGNORED_REASON, STALE_REASON};

/// Ended sessions deleted per write on the ingest server's store thread, at most.
const SESSIONS_PER_DELETE: usize = 50;

/// One day.
const DAY: Duration = Duration::from_hours(24);

/// What retention keeps, when it runs, and how much each step may do. [`Default`] holds the
/// spec's values (PRD 03 FR-7, spec question Q32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionConfig {
    /// How long events are kept, by their timestamp. Default 7 days.
    pub events: Duration,
    /// How long an ended session is kept after it ended. Default 7 days.
    pub ended_sessions: Duration,
    /// How long a session with no PID may go without an event before it is ended as stale
    /// (FR-16). Default 1 day.
    pub stale_after: Duration,
    /// Time between passes; the first runs at startup. Default 1 hour.
    pub interval: Duration,
    /// Rows deleted per transaction. Default 500.
    pub batch: usize,
    /// Pause after each batch and vacuum step, so the ingest server's writer gets the lock.
    /// Default 5 ms.
    pub pause: Duration,
    /// Pages returned to the file system per vacuum step. Default 256 (1 MiB of 4 KiB pages).
    pub vacuum_pages: u32,
    /// Vacuum steps per pass at most. Default 64.
    pub vacuum_steps: u32,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            events: 7 * DAY,
            ended_sessions: 7 * DAY,
            stale_after: DAY,
            interval: Duration::from_hours(1),
            batch: 500,
            pause: Duration::from_millis(5),
            vacuum_pages: 256,
            vacuum_steps: 64,
        }
    }
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Sessions ended as stale.
    pub ended_stale: usize,
    /// Ended sessions deleted.
    pub deleted_sessions: Vec<SessionKey>,
    /// Events deleted, by age or with their session.
    pub deleted_events: usize,
    /// Pages returned to the file system.
    pub freed_pages: u64,
    /// Free pages left for the next pass.
    pub free_pages_left: u64,
    /// The pass stopped early because the server is shutting down.
    pub interrupted: bool,
}

/// Why a pass failed. What it committed before stays committed.
#[derive(Debug)]
pub enum RetentionError {
    /// The database failed.
    Store(StoreError),
    /// The ingest server's store thread did not commit the write: it failed (and logged why), or
    /// the thread has stopped.
    Writer,
}

impl std::fmt::Display for RetentionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(error) => write!(f, "{error}"),
            Self::Writer => write!(f, "the store thread did not commit a retention write"),
        }
    }
}

impl std::error::Error for RetentionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            Self::Writer => None,
        }
    }
}

impl From<StoreError> for RetentionError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// The writes a pass makes through the connection that ingests events, so they are ordered with
/// the batches it commits and reported to the app like them. The ingest server's store thread
/// implements it; so does a [`Store`] by itself, for tests and tools.
pub trait Writer {
    /// Stores and applies `events`, as one batch.
    ///
    /// # Errors
    ///
    /// When they could not be committed.
    fn append(&mut self, events: Vec<SessionEvent>) -> Result<(), RetentionError>;

    /// Deletes each of `keys` still Ended since before `before`
    /// ([`Store::delete_ended_sessions`]); returns the sessions deleted.
    ///
    /// # Errors
    ///
    /// When the delete could not be committed.
    fn delete_ended(
        &mut self,
        keys: Vec<SessionKey>,
        before: Timestamp,
    ) -> Result<Vec<SessionKey>, RetentionError>;
}

impl Writer for Store {
    fn append(&mut self, events: Vec<SessionEvent>) -> Result<(), RetentionError> {
        self.append_all(&events)?;
        Ok(())
    }

    fn delete_ended(
        &mut self,
        keys: Vec<SessionKey>,
        before: Timestamp,
    ) -> Result<Vec<SessionKey>, RetentionError> {
        Ok(self.delete_ended_sessions(&keys, before)?)
    }
}

/// `now` less `age`, never before 1970.
fn ago(now: Timestamp, age: Duration) -> Timestamp {
    let age = u64::try_from(age.as_micros()).unwrap_or(u64::MAX);
    Timestamp::from_micros(now.as_micros().saturating_sub(age))
}

/// Whether staleness ends `state` at `now` (FR-16): it is not Ended, liveness cannot watch it
/// ([`watchable`]), and its newest event is at least `after` old.
#[must_use]
pub fn is_stale(state: &SessionState, now: Timestamp, after: Duration) -> bool {
    stale_since(state, state.last_event_at(), now, after, &watchable)
}

/// [`is_stale`], with the session last heard from at `heard` rather than its newest event's
/// time (the store's, which is never later than when that event was stored), and `watched` saying
/// whether liveness watches it.
fn stale_since(
    state: &SessionState,
    heard: Timestamp,
    now: Timestamp,
    after: Duration,
    watched: &dyn Fn(&SessionState) -> bool,
) -> bool {
    state.status() != Status::Ended && !watched(state) && heard <= ago(now, after)
}

/// A synthetic `session.ended` for `state` at `at`, with `reason`: how the backend ends a session
/// no hook ended (staleness here, a process exit in liveness). Its id is derived from the session
/// and its newest event, so ending the same silence twice stores it once. It is never dated before
/// the session's newest event: a session a producer dated in the future still ends.
#[must_use]
pub fn synthetic_end(state: &SessionState, reason: &str, at: Timestamp) -> SessionEvent {
    let key = state.key();
    let source = serde_json::to_value(key.source)
        .ok()
        .and_then(|source| source.as_str().map(str::to_owned))
        .unwrap_or_default();
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!(
            "nakama-{reason}-{source}-{}-{}",
            key.id,
            state.last_event_at().as_micros()
        ),
        timestamp: at.max(Timestamp::from_micros(
            state.last_event_at().as_micros().saturating_add(1),
        )),
        session: key.clone(),
        tool: state
            .facts()
            .tool
            .get()
            .cloned()
            .unwrap_or(ReportingTool::Unknown { process_name: None }),
        pid: None,
        cwd: None,
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::SessionEnded(SessionEnded {
            reason: Some(reason.to_owned()),
        }),
    }
}

/// Runs one pass of every rule at `now` (module docs): reads and bulk deletes through `store`,
/// a connection of the pass's own; the writes the app sees through `writer`. `watched` says
/// whether liveness watches a session, which staleness then leaves alone ([`watchable`] when
/// liveness runs with nothing it failed to watch). `stop` is checked between batches: once it
/// returns true, the pass returns what it did so far.
///
/// # Errors
///
/// When the database or the writer fails. What was committed before stays committed, and the next
/// pass picks up from there.
pub fn run_pass(
    store: &mut Store,
    writer: &mut impl Writer,
    config: &RetentionConfig,
    now: Timestamp,
    watched: &dyn Fn(&SessionState) -> bool,
    stop: &dyn Fn() -> bool,
) -> Result<PassReport, RetentionError> {
    let mut report = PassReport::default();
    let batch = config.batch.max(1);
    // After each batch: return the batch's write-ahead log pages to the database on this
    // connection, so no ingest commit runs a large checkpoint for it, then let the writer in.
    let pause = |store: &Store| {
        store.checkpoint();
        std::thread::sleep(config.pause);
    };

    // 1. Staleness.
    let stale: Vec<SessionEvent> = store
        .silent_since(ago(now, config.stale_after))?
        .iter()
        .filter(|(state, heard)| stale_since(state, *heard, now, config.stale_after, watched))
        .map(|(state, _)| synthetic_end(state, STALE_REASON, now))
        .collect();
    let ended_stale = stale.len();
    for events in stale.chunks(batch) {
        writer.append(events.to_vec())?;
    }

    // 2. Ended sessions.
    let mut deleted_sessions = Vec::new();
    let mut deleted_events = 0;
    let ended_before = ago(now, config.ended_sessions);
    let mut stopped = false;
    // Fewer sessions per final delete than rows per batch: each one also deletes the session's
    // index rows, on the ingest server's store thread.
    let sessions_per_delete = batch.min(SESSIONS_PER_DELETE);
    'sessions: loop {
        let keys = store.ended_before(ended_before, sessions_per_delete)?;
        if keys.is_empty() {
            break;
        }
        for key in &keys {
            loop {
                if stop() {
                    stopped = true;
                    break 'sessions;
                }
                // Deletes nothing once an event resumed the session.
                let deleted = store.delete_session_events(key, ended_before, batch)?;
                deleted_events += deleted;
                if deleted < batch {
                    break;
                }
                pause(store);
            }
        }
        let deleted = writer.delete_ended(keys.clone(), ended_before)?;
        let more = keys.len() == sessions_per_delete && !deleted.is_empty();
        deleted_sessions.extend(deleted);
        if !more {
            break;
        }
        pause(store);
    }
    report.ended_stale = ended_stale;
    report.deleted_sessions = deleted_sessions;
    report.deleted_events = deleted_events;
    if stopped {
        report.interrupted = true;
        return Ok(report);
    }

    // 3. Events by age.
    let events_before = ago(now, config.events);
    loop {
        if stop() {
            report.interrupted = true;
            return Ok(report);
        }
        let deleted = store.delete_events_before(events_before, batch)?;
        report.deleted_events += deleted;
        if deleted < batch {
            break;
        }
        pause(store);
    }

    store.checkpoint();

    // 4. Vacuum, in bounded steps.
    report.free_pages_left = store.free_pages()?;
    for _ in 0..config.vacuum_steps {
        if report.free_pages_left == 0 {
            break;
        }
        if stop() {
            report.interrupted = true;
            break;
        }
        let vacuumed = store.vacuum_step(config.vacuum_pages)?;
        report.freed_pages += vacuumed.freed();
        report.free_pages_left = vacuumed.after;
        if vacuumed.freed() == 0 {
            break;
        }
        pause(store);
    }
    store.checkpoint();
    Ok(report)
}

/// The clock passes read: [`Timestamp::now`] in the app, a fake one in tests.
pub type Clock = Arc<dyn Fn() -> Timestamp + Send + Sync>;

/// The running retention thread.
#[derive(Debug)]
pub(crate) struct RetentionThread {
    stop: Arc<AtomicBool>,
    wake: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// Ends every open session `ignore` hides by its project folder or launcher, with a synthetic
/// `session.ended` (reason [`IGNORED_REASON`]) written through `writer`, at most `batch` per
/// write. Returns how many. Nothing to do with an empty list.
///
/// A session the list hides only through its repository's folder is not ended: its events are
/// still stored ([`crate::ignore`]), so it never stays behind.
///
/// # Errors
///
/// When the database or the writer fails.
pub fn end_ignored(
    store: &Store,
    writer: &mut impl Writer,
    ignore: &Matcher,
    now: Timestamp,
    batch: usize,
) -> Result<usize, RetentionError> {
    if ignore.is_empty() {
        return Ok(0);
    }
    let ends: Vec<SessionEvent> = store
        .open_sessions()?
        .iter()
        .filter(|state| {
            let facts = state.facts();
            let folders = [facts.project_dir.get(), facts.start_cwd.get()];
            ignore.hides(
                folders.into_iter().flatten().map(String::as_str),
                state.launcher(),
            )
        })
        .map(|state| synthetic_end(state, IGNORED_REASON, now))
        .collect();
    for events in ends.chunks(batch.max(1)) {
        writer.append(events.to_vec())?;
    }
    Ok(ends.len())
}

/// Starts a thread that runs a pass at once and then every [`RetentionConfig::interval`], on a
/// connection of its own to the database at `path`, writing through `writer`. With `ignore`, each
/// pass first ends the sessions it hides ([`end_ignored`]), and a change to it starts a pass at
/// once. With `unwatched`, staleness also covers the sessions liveness could not watch.
pub(crate) fn spawn(
    path: PathBuf,
    mut writer: impl Writer + Send + 'static,
    config: RetentionConfig,
    clock: Clock,
    ignore: Option<Arc<Ignore>>,
    unwatched: Option<Arc<Unwatched>>,
) -> std::io::Result<RetentionThread> {
    let stop = Arc::new(AtomicBool::new(false));
    let (wake, sleep) = mpsc::channel::<()>();
    if let Some(ignore) = &ignore {
        let wake = wake.clone();
        ignore.on_change(move || {
            // Fails only once the thread is gone.
            let _ = wake.send(());
        });
    }
    let stopping = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("nakama-retention".to_owned())
        .spawn(move || {
            let stopped = || stopping.load(Ordering::Relaxed);
            let watched = |state: &SessionState| match &unwatched {
                Some(unwatched) => unwatched.watches(state),
                None => watchable(state),
            };
            let mut store: Option<Store> = None;
            loop {
                if store.is_none() {
                    store = Store::open(&path)
                        .inspect_err(|error| {
                            tracing::warn!(%error, "retention could not open the database");
                        })
                        .ok();
                }
                if let Some(store) = &mut store {
                    let now = clock();
                    let ended_ignored = ignore.as_ref().map_or(Ok(0), |ignore| {
                        end_ignored(store, &mut writer, &ignore.matcher(), now, config.batch)
                    });
                    match ended_ignored {
                        Ok(0) => {}
                        Ok(ended) => tracing::info!(ended, "ended sessions the ignore list hides"),
                        Err(error) => tracing::warn!(%error, "ending ignored sessions failed"),
                    }
                    match run_pass(store, &mut writer, &config, now, &watched, &stopped) {
                        Ok(report) => tracing::info!(
                            ended_stale = report.ended_stale,
                            deleted_sessions = report.deleted_sessions.len(),
                            deleted_events = report.deleted_events,
                            freed_pages = report.freed_pages,
                            free_pages_left = report.free_pages_left,
                            "retention pass done"
                        ),
                        Err(error) => tracing::warn!(%error, "a retention pass failed"),
                    }
                }
                // A stop sends a wake-up after setting the flag, which ends the wait at once; so
                // does a change to the ignore list, which runs a pass now.
                match sleep.recv_timeout(config.interval) {
                    Ok(()) | Err(RecvTimeoutError::Timeout) if !stopped() => {}
                    _ => break,
                }
            }
        })?;
    Ok(RetentionThread {
        stop,
        wake: Some(wake),
        thread: Some(thread),
    })
}

impl RetentionThread {
    /// Stops the thread after the batch it is on, and waits for it. Blocks.
    pub(crate) fn stop(self) {
        drop(self);
    }
}

/// Dropping the thread's handle stops it too, so it never outlives the server, even on an error
/// path: it holds a handle to the store thread, which would otherwise never finish.
impl Drop for RetentionThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The ignore list may hold another sender, so the channel stays open: wake the thread.
        if let Some(wake) = self.wake.take() {
            let _ = wake.send(());
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the retention thread panicked");
        }
    }
}

#[cfg(test)]
mod tests;
