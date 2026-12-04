//! The ingest server (PRD 03 FR-1 to FR-4): producers' batches in, stored and applied events out.
//!
//! Producers (the hook helper, later the OpenCode plugin and the MCP server) connect to a Unix
//! socket at `~/.nakama/nakama.sock` and write newline-delimited JSON, one [`Batch`] per line
//! ([`nakama_schema::framing`], spec question Q2). The socket is the only endpoint: there is no
//! TCP listener.
//!
//! # Lifecycle
//!
//! [`IngestServer::bind`] runs synchronously, before the app shows anything:
//!
//! 1. It creates the socket's directory with mode 0700, or tightens an existing one to 0700. The
//!    directory, and later the lock file and any socket found, must belong to the user Nakama runs
//!    as ([`IngestError::NotOwned`]).
//! 2. It takes an exclusive lock on a lock file next to the socket (`nakama.sock.lock`). The lock
//!    is the single-instance check (the file is opened with `O_NOFOLLOW`): if another Nakama holds it, binding fails with
//!    [`IngestError::AlreadyRunning`] and the caller exits. The kernel releases the lock when its
//!    holder exits, however it exits, so a crashed run never blocks the next one.
//! 3. With the lock held, a socket file left at the path can only be stale, from a run that
//!    crashed. One that belongs to another user is removed without being trusted. For the user's
//!    own, as a second check it connects first: if something answers, it is left alone and
//!    binding fails with [`IngestError::AlreadyRunning`]; if the connection is refused, the file
//!    is removed. A path that is not a socket is never removed
//!    ([`IngestError::SocketPathOccupied`]).
//! 4. It opens the [`Store`], so a database that cannot be opened fails here, before any producer
//!    can connect.
//! 5. It binds the socket and sets it to mode 0600. The 0700 directory already keeps other users
//!    out while the mode changes.
//!
//! [`IngestServer::run`] then accepts connections until its shutdown future completes.
//!
//! # Per connection
//!
//! Connections are handled concurrently, one task each, up to [`IngestConfig::max_connections`]
//! at once; further producers wait in the kernel's queue until a slot frees. The kernel refuses a
//! connect outright while that queue holds 128 connections (macOS's `kern.ipc.somaxconn`, which
//! also caps `listen`). The server accepts tens of thousands of connections per second, so only a
//! burst can reach that, but a producer that does not retry loses its batch then; the hook helper
//! retries within its connect budget (HKH-7). Each line is capped at [`MAX_LINE_BYTES`] (16 MiB,
//! spec question Q30) while it is read, so a longer line is never buffered: it is dropped and
//! logged as an error, and the connection reads on from the next line.
//! A line that has started must keep arriving: with no new bytes for
//! [`IngestConfig::line_progress_timeout`], the partial line is dropped and the connection
//! closed. Idle time between lines never times out, so a connection can wait for a reply.
//! Every other line is validated against the generated JSON Schema before it is deserialized
//! ([`nakama_schema::framing::decode_batch`]). A rejected line is logged with its reason, its
//! size and the peer (its process id and a connection number), never with its contents, which
//! may hold prompt previews.
//!
//! A valid batch goes to the store as one transaction ([`Store::append_all`]), and the connection
//! reads its next line only once that batch is committed. One connection's batches are therefore
//! stored in the order they were sent.
//!
//! # Requests
//!
//! A batch that carries a [`Request`](nakama_schema::Request) (spec question Q2) is answered with
//! exactly one response line on the same connection, once its batch is committed: the server's
//! [`Responder`] gives the answer ([`IngestServer::with_responder`]; without one, every request is
//! rejected as unsupported at once). While the responder works, the connection is watched, and
//! the request is dropped unanswered when the producer closes it or the request's own timeout
//! passes, which is clamped to [`IngestConfig::max_request_wait`]. Bytes that arrive before the
//! answer are a protocol error: the request is answered `rejected` and the connection closed.
//! A line that fails validation is answered with a `rejected` response when its request's id can
//! be read. A batch without a request gets nothing back, as it always has.
//!
//! The responder does not learn whether its answer reached the producer: a producer that gives up
//! just as the answer is written loses it.
//!
//! # The store thread
//!
//! The [`Store`] blocks and is not `Sync`, so one dedicated thread owns it and applies batches in
//! the order they arrive, through a bounded queue: when the store falls behind, connections wait
//! instead of memory growing. After each committed batch that changed sessions, the thread calls
//! the `on_change` callback given to [`IngestServer::run`] with their new states, in commit order.
//! That callback is where the UI bridge (ING-4) emits its event. A panic in it is caught and
//! logged, and the thread goes on (release builds abort on panic instead). Should the thread stop
//! anyway, it logs that at once, and each batch that arrives later is counted
//! ([`IngestStats::batches_lost`]) and logged.
//!
//! The UI records when the user saw a session (PRD 03 FR-18b) through the same queue
//! ([`SeenWriter`]), in order with the batches; a session that changes is reported through
//! `on_change` too.
//!
//! # Retention
//!
//! When [`IngestConfig::retention`] is set, [`IngestServer::run`] also starts the retention thread
//! ([`crate::retention`]): a pass at startup and then on a schedule, on a database connection of
//! its own. The writes the app must see in order with ingested batches (synthetic `session.ended`
//! events for stale sessions, the final delete of ended sessions) go through the store thread;
//! deleted sessions are reported to the callback set with [`IngestServer::on_removed`]. Shutdown
//! stops the thread after the batch it is on, before the store thread finishes.
//!
//! # Liveness
//!
//! When [`IngestConfig::liveness`] is set, the store thread follows each session's agent process
//! as it commits batches, and [`IngestServer::run`] starts the liveness thread, which checks the
//! open sessions' processes at startup and reports each exit to the store thread, which ends the
//! sessions still open on that process ([`crate::liveness`]). Those ends are Nakama's own events,
//! like retention's, and reach `on_change` like any batch. Shutdown stops the thread before the
//! store thread finishes.
//!
//! # Answered permissions
//!
//! When [`IngestConfig::answer_unreminded`] is set and the app says prompts are reminded
//! ([`IngestServer::reminders`]), the store thread works out, after each batch it commits, when a
//! permission prompt with no reminder is due an answer, and [`IngestServer::run`] starts the
//! answering thread, which wakes then and has the store thread write it ([`crate::answered`],
//! HKH-9). Those answers are Nakama's own events, like retention's, and reach `on_change` like any
//! batch. Shutdown stops the thread before the store thread finishes.
//!
//! # Shutdown
//!
//! When the shutdown future completes, the server removes the socket file so no new producer
//! finds it, accepts the connections already queued in the kernel, closes the listener, waits for
//! open connections to finish (up to [`IngestConfig::shutdown_grace`]), and waits for the store
//! thread to commit everything queued. Only then does it release the lock.
//!
//! [`Batch`]: nakama_schema::Batch
//! [`MAX_LINE_BYTES`]: nakama_schema::limits::MAX_LINE_BYTES

mod connection;
mod line;
mod live;
mod respond;
mod socket;
mod writer;

use std::fmt;
use std::future::{Future, poll_fn};
use std::io;
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::Poll;
use std::time::Duration;

use tokio::net::UnixStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use nakama_schema::{SessionKey, Timestamp};

use crate::answered::{self, Reminders};
use crate::ignore::Ignore;
use crate::liveness::{self, LivenessConfig};
use crate::reducer::SessionState;
use crate::retention::{self, RetentionConfig};
use crate::store::{self, Intake, NoIntake, Store, StoreError};

pub use live::LiveIntake;
pub use respond::{Responder, ResponseFuture, Unanswered, Unsupported};
pub use socket::{SOCKET_DIR, SOCKET_FILE, default_socket_path, lock_path};
pub use writer::{EventWriter, MarkSeenError, SeenWriter};

/// How long [`IngestServer::run`] waits, by default, for open connections to finish after it is
/// told to shut down.
pub const DEFAULT_SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// How many connections the server handles at once by default ([`IngestConfig::max_connections`]).
/// With the 16 MiB line cap, this bounds what partial lines can hold to 4 GiB in the worst case;
/// real batches are a few kilobytes.
pub const DEFAULT_MAX_CONNECTIONS: usize = 256;

/// How long, by default, a started line may go without new bytes before its connection is closed
/// ([`IngestConfig::line_progress_timeout`]).
pub const DEFAULT_LINE_PROGRESS_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest a request waits for its answer by default ([`IngestConfig::max_request_wait`]):
/// [`nakama_schema::limits::MAX_REQUEST_WAIT_MS`].
pub const DEFAULT_MAX_REQUEST_WAIT: Duration =
    Duration::from_millis(nakama_schema::limits::MAX_REQUEST_WAIT_MS as u64);

/// Where the ingest server listens and stores, and how it shuts down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestConfig {
    /// The socket producers connect to. Its directory is created with mode 0700.
    pub socket_path: PathBuf,
    /// The SQLite database ([`Store::open`]).
    pub database_path: PathBuf,
    /// How long shutdown waits for open connections to finish before it closes them, or `None`
    /// to wait for every connection to close on its own.
    pub shutdown_grace: Option<Duration>,
    /// How many connections are handled at once. Further producers wait in the kernel's queue
    /// until one closes. At least 1.
    pub max_connections: usize,
    /// How long a line that has started may go without new bytes before its connection is closed
    /// and the partial line dropped. Idle time between lines never times out.
    pub line_progress_timeout: Duration,
    /// The longest a request waits for its answer: a request's own
    /// [`timeout_ms`](nakama_schema::Request::timeout_ms) is clamped to it, so no producer holds a
    /// connection slot and a pending answer longer.
    pub max_request_wait: Duration,
    /// Retention and staleness ([`crate::retention`]), or `None` to keep everything.
    pub retention: Option<RetentionConfig>,
    /// Liveness ([`crate::liveness`]): sessions end when their process exits. `None` to watch
    /// nothing.
    pub liveness: Option<LivenessConfig>,
    /// How long after a permission request its reminder must have come, before a prompt with no
    /// reminder counts as answered ([`crate::answered`]), or `None` never to answer one. Even
    /// with a grace, nothing is answered until the app says prompts are reminded
    /// ([`IngestServer::reminders`]).
    pub answer_unreminded: Option<Duration>,
}

impl IngestConfig {
    /// A configuration with the given paths and the defaults: [`DEFAULT_SHUTDOWN_GRACE`],
    /// [`DEFAULT_MAX_CONNECTIONS`], [`DEFAULT_LINE_PROGRESS_TIMEOUT`] and
    /// [`DEFAULT_MAX_REQUEST_WAIT`], with no retention and no
    /// liveness (set [`IngestConfig::retention`] and [`IngestConfig::liveness`] to turn them on;
    /// [`IngestConfig::default_paths`] does).
    #[must_use]
    pub fn new(socket_path: PathBuf, database_path: PathBuf) -> Self {
        Self {
            socket_path,
            database_path,
            shutdown_grace: Some(DEFAULT_SHUTDOWN_GRACE),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            line_progress_timeout: DEFAULT_LINE_PROGRESS_TIMEOUT,
            max_request_wait: DEFAULT_MAX_REQUEST_WAIT,
            retention: None,
            liveness: None,
            answer_unreminded: None,
        }
    }

    /// The real paths (spec question Q6): the socket at `~/.nakama/nakama.sock` and the database
    /// in `~/Library/Application Support/dev.atlow.nakama/`, with the default retention and
    /// liveness. `None` when the home directory is unknown.
    #[must_use]
    pub fn default_paths() -> Option<Self> {
        let mut config = Self::new(default_socket_path()?, store::default_path()?);
        config.retention = Some(RetentionConfig::default());
        config.liveness = Some(LivenessConfig::default());
        config.answer_unreminded = Some(answered::GRACE);
        Some(config)
    }
}

/// A bound ingest server: it holds the single-instance lock, the listening socket and the open
/// store, and starts accepting connections when [`IngestServer::run`] is awaited.
///
/// Dropping it without running it removes the socket file and releases the lock.
#[derive(Debug)]
pub struct IngestServer {
    listener: std::os::unix::net::UnixListener,
    store: Store,
    retention: Box<Retention>,
    shutdown_grace: Option<Duration>,
    max_connections: usize,
    line_progress_timeout: Duration,
    /// What the store asks about each event beyond the event ([`IngestServer::with_intake`]).
    intake: Box<dyn Intake + Send>,
    /// Who answers requests ([`IngestServer::with_responder`]), and how long they may wait.
    /// Boxed, like `retention`, to keep the server small to move.
    requests: Box<respond::Requests>,
    /// When the last valid batch arrived ([`IngestServer::activity`]).
    activity: Activity,
    // Last: removes the socket file, then releases the lock, after everything above is closed.
    socket: socket::SocketGuard,
}

impl IngestServer {
    /// Takes the single-instance lock, clears a stale socket, opens the store and binds the
    /// socket (see the [module documentation](self)). Needs no async runtime.
    ///
    /// # Errors
    ///
    /// [`IngestError::AlreadyRunning`] when another server owns the socket; the caller should
    /// exit. [`IngestError::SocketPathOccupied`] when something other than a socket is at the
    /// path. [`IngestError::Io`] or [`IngestError::Store`] when a file cannot be created or the
    /// database cannot be opened.
    pub fn bind(config: &IngestConfig) -> Result<Self, IngestError> {
        let lock = socket::lock(&config.socket_path)?;
        socket::clear_stale(&config.socket_path)?;
        let store = Store::open(&config.database_path).map_err(IngestError::Store)?;
        let (listener, socket) = socket::bind(&config.socket_path, lock)?;
        Ok(Self {
            listener,
            store,
            retention: Box::new(Retention {
                database_path: config.database_path.clone(),
                config: config.retention.clone(),
                clock: Arc::new(Timestamp::now),
                on_removed: None,
                ignore: None,
                liveness: config.liveness.clone(),
                queue: writer::Queue::new(),
                answer_unreminded: config.answer_unreminded,
                reminders: Reminders::default(),
                unwatched: Arc::default(),
            }),
            shutdown_grace: config.shutdown_grace,
            max_connections: config.max_connections.clamp(1, Semaphore::MAX_PERMITS),
            line_progress_timeout: config.line_progress_timeout,
            intake: Box::new(NoIntake),
            requests: Box::new(respond::Requests::new(config.max_request_wait)),
            activity: Activity::default(),
            socket,
        })
    }

    /// Records when the user saw a session (PRD 03 FR-18b) through the store thread, for the UI's
    /// commands. Usable before [`IngestServer::run`] (calls wait for it to start) and failing
    /// once the server has stopped.
    #[must_use]
    pub fn seen_writer(&self) -> SeenWriter {
        self.retention.queue.seen_writer()
    }

    /// Writes Nakama's own events through the store thread without waiting ([`EventWriter`]).
    /// Usable before [`IngestServer::run`] (events wait in the queue for it to start).
    #[must_use]
    pub fn event_writer(&self) -> EventWriter {
        self.retention.queue.event_writer()
    }

    /// Whether liveness follows a session's process, shared with the caller: it answers from
    /// when liveness starts, and says no for every session when liveness is off or cannot start.
    #[must_use]
    pub fn liveness(&self) -> Arc<liveness::Unwatched> {
        Arc::clone(&self.retention.unwatched)
    }

    /// When this server last received a valid batch, shared with the caller: the installer's
    /// check that a connected Claude Code is reporting (spec question Q40, INS-9) reads it.
    #[must_use]
    pub fn activity(&self) -> Activity {
        self.activity.clone()
    }

    /// Whether permission prompts are reminded, shared with the caller, which sets it from the
    /// installer's health: Nakama's `Notification` hook is installed and Claude Code runs hooks.
    /// Off until set. While it is off, no prompt is answered ([`crate::answered`]).
    #[must_use]
    pub fn reminders(&self) -> Reminders {
        self.retention.reminders.clone()
    }

    /// Has the store ask `intake` about each event: its session's launching app, and whether the
    /// session is ignored ([`Store::append_all_with`]). Without one, it asks nothing.
    #[must_use]
    pub fn with_intake(mut self, intake: impl Intake + Send + 'static) -> Self {
        self.intake = Box::new(intake);
        self
    }

    /// Has `responder` answer the requests producers send (spec question Q2). Without one, every
    /// request is rejected as unsupported at once ([`Unsupported`]).
    #[must_use]
    pub fn with_responder(mut self, responder: impl Responder + 'static) -> Self {
        self.requests.responder = Arc::new(responder);
        self
    }

    /// Applies `ignore` (PRD 03 FR-18): the store drops ignored sessions' events and resolves each
    /// session's launching app ([`LiveIntake`]), and retention ends the stored sessions the list
    /// comes to hide ([`retention::end_ignored`]), at once when it changes.
    #[must_use]
    pub fn with_ignore(mut self, ignore: Arc<Ignore>) -> Self {
        self.intake = Box::new(LiveIntake::new(Arc::clone(&ignore)));
        self.retention.ignore = Some(ignore);
        self
    }

    /// Calls `on_removed` on the store thread with the sessions each retention pass deleted, in
    /// order with the batches `on_change` reports ([`IngestServer::run`]). Keep it short too.
    pub fn on_removed(&mut self, on_removed: impl FnMut(Vec<SessionKey>) + Send + 'static) {
        self.retention.on_removed = Some(Box::new(on_removed));
    }

    /// Reads retention's time from `clock` instead of the system clock. For tests.
    pub fn set_clock(&mut self, clock: retention::Clock) {
        self.retention.clock = clock;
    }

    /// The socket this server listens on.
    #[must_use]
    pub fn socket_path(&self) -> &Path {
        self.socket.path()
    }

    /// Accepts connections and stores their batches until `shutdown` completes, then shuts down
    /// (see the [module documentation](self)) and returns what it handled.
    ///
    /// `on_change` runs on the store thread after each committed batch that changed sessions,
    /// with their new states, once per session per batch. The UI bridge (ING-4) hooks in here.
    /// Keep it short: the next batch waits for it.
    ///
    /// Must run inside a Tokio runtime with I/O and time enabled.
    ///
    /// # Errors
    ///
    /// When the listener cannot be registered with the runtime or the store thread cannot be
    /// started. Errors on single connections are logged, never returned.
    ///
    /// Once the future returns, or is dropped, even before it first ran, [`Activity::stopped`]
    /// says so.
    pub fn run<F>(
        self,
        on_change: F,
        shutdown: impl Future<Output = ()>,
    ) -> impl Future<Output = io::Result<IngestStats>>
    where
        F: FnMut(Vec<SessionState>) + Send + 'static,
    {
        let stopped = StopOnDrop(self.activity.clone());
        async move {
            let _stopped = stopped;
            self.serve(on_change, shutdown).await
        }
    }

    /// [`run`](Self::run)'s work.
    async fn serve<F>(
        self,
        on_change: F,
        shutdown: impl Future<Output = ()>,
    ) -> io::Result<IngestStats>
    where
        F: FnMut(Vec<SessionState>) + Send + 'static,
    {
        let Self {
            listener,
            store,
            retention,
            shutdown_grace,
            max_connections,
            line_progress_timeout,
            intake,
            requests,
            activity,
            mut socket,
        } = self;
        let counters = Arc::new(Counters {
            activity,
            ..Counters::default()
        });
        let listener = tokio::net::UnixListener::from_std(listener)?;
        let Started {
            writer,
            retention,
            liveness,
            answering,
        } = (*retention).start(store, intake, Box::new(on_change), &counters)?;
        let mut connections =
            Connections::new(writer.handle(), &counters, *requests, line_progress_timeout);
        let permits = Arc::new(Semaphore::new(max_connections));
        tracing::info!(socket = %socket.path().display(), "ingest server listening");

        let mut shutdown = pin!(shutdown);
        loop {
            // A free slot first, so at most `max_connections` are open; the rest wait in the
            // kernel's queue.
            let Some(permit) = until(shutdown.as_mut(), Arc::clone(&permits).acquire_owned()).await
            else {
                break;
            };
            let permit = permit.map_err(io::Error::other)?;
            match until(shutdown.as_mut(), listener.accept()).await {
                None => break,
                Some(Ok((stream, _))) => connections.spawn(stream, Some(permit)),
                Some(Err(error)) => {
                    // Such as running out of file descriptors. Pause, so a persistent error does
                    // not spin.
                    tracing::warn!(%error, "accepting a connection failed");
                    tokio::time::sleep(ACCEPT_ERROR_PAUSE).await;
                }
            }
            connections.reap();
        }

        tracing::info!("ingest server shutting down");
        // No new producer finds the socket from here on; connections already queued are kept.
        socket.unlink();
        let listener = listener.into_std()?;
        listener.set_nonblocking(true)?;
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    // One connection failing to register does not stop the others.
                    match stream
                        .set_nonblocking(true)
                        .and_then(|()| UnixStream::from_std(stream))
                    {
                        // Already queued and written to: taken past the connection cap, which the
                        // kernel's queue (128 on macOS) bounds.
                        Ok(stream) => connections.spawn(stream, None),
                        Err(error) => {
                            tracing::warn!(%error, "registering a queued connection failed");
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    tracing::warn!(%error, "accepting a queued connection failed");
                    break;
                }
            }
        }
        drop(listener);
        connections.finish(shutdown_grace).await;
        // Retention and liveness hold handles to the store thread too; each stops after its
        // current batch.
        if let Some(retention) = retention {
            tokio::task::spawn_blocking(move || retention.stop())
                .await
                .map_err(io::Error::other)?;
        }
        if let Some(liveness) = liveness {
            tokio::task::spawn_blocking(move || liveness.stop())
                .await
                .map_err(io::Error::other)?;
        }
        if let Some(answering) = answering {
            tokio::task::spawn_blocking(move || answering.stop())
                .await
                .map_err(io::Error::other)?;
        }
        // Every connection is done, so the queue is closed once the writer's own handle goes.
        tokio::task::spawn_blocking(move || writer.finish())
            .await
            .map_err(io::Error::other)?;
        drop(socket);
        let stats = counters.snapshot();
        tracing::info!(?stats, "ingest server stopped");
        Ok(stats)
    }
}

/// What the server needs to start the store thread and run retention and liveness: the thread's
/// queue, where the database is, the rules (`None` keeps everything, or watches nothing), the
/// clock, and the removal callback.
struct Retention {
    database_path: PathBuf,
    config: Option<RetentionConfig>,
    clock: retention::Clock,
    on_removed: Option<writer::OnRemoved>,
    /// The ignore list retention ends hidden sessions for ([`IngestServer::with_ignore`]).
    ignore: Option<Arc<Ignore>>,
    /// Liveness ([`IngestConfig::liveness`]).
    liveness: Option<LivenessConfig>,
    /// The store thread's queue, made at bind so [`IngestServer::seen_writer`] works before
    /// `run`.
    queue: writer::Queue,
    /// [`IngestConfig::answer_unreminded`].
    answer_unreminded: Option<Duration>,
    /// Whether permission prompts are reminded ([`IngestServer::reminders`]).
    reminders: Reminders,
    /// The sessions liveness could not watch ([`IngestServer::liveness`]).
    unwatched: Arc<liveness::Unwatched>,
}

impl Retention {
    /// Starts the store thread, which owns `store` and asks `intake` about each producer's event,
    /// the liveness thread when liveness is on, and the retention thread when retention is on,
    /// which both write through the store thread.
    fn start(
        self,
        store: Store,
        intake: Box<dyn Intake + Send>,
        on_change: writer::OnChange,
        counters: &Arc<Counters>,
    ) -> io::Result<Started> {
        let Self {
            database_path,
            config,
            clock,
            on_removed,
            ignore,
            liveness,
            queue,
            answer_unreminded,
            reminders,
            unwatched,
        } = self;
        let callbacks = writer::Callbacks {
            on_change,
            on_removed,
        };
        // Without a kqueue the server still runs: sessions then end by their hooks alone.
        let (tracker, waiter, unwatched) = match liveness
            .map(|liveness| liveness::new(&liveness, Box::new(liveness::LiveTable), unwatched))
            .transpose()
        {
            Ok(Some((tracker, waiter, unwatched))) => {
                (Some(tracker), Some(waiter), Some(unwatched))
            }
            Ok(None) => (None, None, None),
            Err(error) => {
                tracing::error!(%error, "liveness could not start: sessions end by their hooks alone");
                (None, None, None)
            }
        };
        let schedule = answer_unreminded.map(|grace| (grace, answered::schedule()));
        let answering = schedule
            .as_ref()
            .map(|(grace, (send, _))| writer::Answering {
                grace: *grace,
                reminders: reminders.clone(),
                schedule: send.clone(),
            });
        let writer = writer::spawn(
            store,
            intake,
            callbacks,
            Arc::clone(counters),
            tracker,
            queue,
            answering,
        )?;
        let answering = match schedule {
            Some((_, (send, due))) => Some(answered::spawn(
                writer.handle(),
                send,
                due,
                Arc::clone(&clock),
            )?),
            None => None,
        };
        let liveness = match waiter {
            Some(waiter) => Some(liveness::spawn(waiter, writer.handle())?),
            None => None,
        };
        let retention = match config {
            Some(config) => Some(retention::spawn(
                database_path,
                writer.handle(),
                config,
                clock,
                ignore,
                unwatched,
            )?),
            None => None,
        };
        Ok(Started {
            writer,
            retention,
            liveness,
            answering,
        })
    }
}

/// The threads [`Retention::start`] started: the store thread, and those that write through it.
struct Started {
    writer: writer::Writer,
    retention: Option<retention::RetentionThread>,
    liveness: Option<liveness::LivenessThread>,
    answering: Option<answered::AnsweringThread>,
}

impl fmt::Debug for Retention {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Retention")
            .field("database_path", &self.database_path)
            .field("config", &self.config)
            .field("on_removed", &self.on_removed.is_some())
            .field("ignore", &self.ignore)
            .field("liveness", &self.liveness)
            .field("answer_unreminded", &self.answer_unreminded)
            .field("reminders", &self.reminders)
            .finish_non_exhaustive()
    }
}

/// Pause after a failed `accept`, so a persistent error (no file descriptors left) does not spin.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(50);

/// Runs `work` until it finishes, or returns `None` as soon as `shutdown` completes. A completed
/// `shutdown` must not be passed again.
async fn until<S, T>(mut shutdown: Pin<&mut S>, work: impl Future<Output = T>) -> Option<T>
where
    S: Future<Output = ()>,
{
    let mut work = pin!(work);
    poll_fn(move |cx| {
        if shutdown.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        work.as_mut().poll(cx).map(Some)
    })
    .await
}

/// The connection tasks of a running server.
struct Connections {
    tasks: JoinSet<()>,
    next_id: u64,
    writer: writer::WriterHandle,
    counters: Arc<Counters>,
    responder: Arc<dyn Responder>,
    timeouts: connection::Timeouts,
}

impl Connections {
    /// No connections yet; each one will store through `writer` and answer with `requests`.
    fn new(
        writer: writer::WriterHandle,
        counters: &Arc<Counters>,
        requests: respond::Requests,
        progress: Duration,
    ) -> Self {
        Self {
            tasks: JoinSet::new(),
            next_id: 0,
            writer,
            counters: Arc::clone(counters),
            responder: requests.responder,
            timeouts: connection::Timeouts {
                progress,
                max_request_wait: requests.max_wait,
            },
        }
    }

    /// Starts a task for `stream`, holding `permit` (its slot under the connection cap) until the
    /// connection closes.
    fn spawn(&mut self, stream: UnixStream, permit: Option<OwnedSemaphorePermit>) {
        self.next_id += 1;
        Counters::bump(&self.counters.connections);
        let handle = connection::handle(
            stream,
            self.next_id,
            self.writer.clone(),
            Arc::clone(&self.counters),
            Arc::clone(&self.responder),
            self.timeouts,
        );
        self.tasks.spawn(async move {
            handle.await;
            drop(permit);
        });
    }

    /// Collects finished tasks, so the set does not grow with every connection.
    fn reap(&mut self) {
        while let Some(result) = self.tasks.try_join_next() {
            report_task(result);
        }
    }

    /// Waits for every connection to finish, up to `grace`, then closes the rest.
    async fn finish(mut self, grace: Option<Duration>) {
        let tasks = &mut self.tasks;
        let all = async {
            while let Some(result) = tasks.join_next().await {
                report_task(result);
            }
        };
        let finished = match grace {
            None => {
                all.await;
                true
            }
            Some(grace) => tokio::time::timeout(grace, all).await.is_ok(),
        };
        if !finished {
            tracing::warn!(
                open = self.tasks.len(),
                "closing connections still open after the shutdown grace period"
            );
            self.tasks.abort_all();
            while self.tasks.join_next().await.is_some() {}
        }
    }
}

fn report_task(result: Result<(), tokio::task::JoinError>) {
    if let Err(error) = result
        && error.is_panic()
    {
        tracing::error!(%error, "a connection task panicked");
    }
}

/// What a server handled, returned by [`IngestServer::run`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IngestStats {
    /// Connections accepted.
    pub connections: u64,
    /// Batches committed to the store.
    pub batches: u64,
    /// Events in committed batches, duplicates included (the store skips those).
    pub events: u64,
    /// Lines dropped for exceeding the line cap.
    pub rejected_too_long: u64,
    /// Lines rejected by validation: not JSON, an unsupported schema version, or not matching
    /// the schema.
    pub rejected_invalid: u64,
    /// Batches the store failed to commit.
    pub store_errors: u64,
    /// Valid batches dropped because the store thread had stopped (it panicked).
    pub batches_lost: u64,
    /// Panics caught in the `on_change` callback. Each one's batch was still stored.
    pub on_change_panics: u64,
    /// Connections closed because a partial line made no progress for
    /// [`IngestConfig::line_progress_timeout`].
    pub stalled: u64,
    /// Response lines written, one per answered request.
    pub responses: u64,
    /// Requests left unanswered: the producer closed the connection or the request's timeout
    /// passed before the answer, or the answer could not be written.
    pub requests_dropped: u64,
}

/// Running totals, shared by the connection tasks and the store thread.
#[derive(Debug, Default)]
struct Counters {
    connections: AtomicU64,
    batches: AtomicU64,
    events: AtomicU64,
    rejected_too_long: AtomicU64,
    rejected_invalid: AtomicU64,
    store_errors: AtomicU64,
    batches_lost: AtomicU64,
    on_change_panics: AtomicU64,
    stalled: AtomicU64,
    responses: AtomicU64,
    requests_dropped: AtomicU64,
    activity: Activity,
}

/// When an [`IngestServer`] last received a valid batch, and whether it has stopped. Touched as
/// the batch arrives, before the store sees it, so a batch of an ignored session's events counts
/// too: it arrived, even though the store drops it. A cheap handle to clone and read from any
/// thread.
#[derive(Debug, Clone, Default)]
pub struct Activity(Arc<ActivityState>);

#[derive(Debug, Default)]
struct ActivityState {
    /// Microseconds since the Unix epoch; 0 for never.
    last_batch: AtomicU64,
    stopped: AtomicBool,
}

impl Activity {
    /// When the last valid batch arrived; `None` before the first.
    #[must_use]
    pub fn last_batch(&self) -> Option<Timestamp> {
        let micros = self.0.last_batch.load(Ordering::Relaxed);
        (micros > 0).then(|| Timestamp::from_micros(micros))
    }

    /// Whether the server has stopped: [`IngestServer::run`] returned, on an error or a shutdown,
    /// or was dropped. No batch arrives after that, so the silence says nothing about whether
    /// sessions report.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }

    /// Records that the server stopped. The server records its own; tests record theirs.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::Relaxed);
    }

    /// Records a batch that arrived now.
    fn touch(&self) {
        self.record(Timestamp::now());
    }

    /// Records a batch that arrived `at`; an earlier time than the last one recorded is ignored.
    /// The server records its own; tests record theirs.
    pub fn record(&self, at: Timestamp) {
        self.0
            .last_batch
            .fetch_max(at.as_micros(), Ordering::Relaxed);
    }
}

/// Records on [`Activity`] that the server stopped when dropped: as [`IngestServer::run`] returns,
/// whatever it returns, or when its future is dropped.
struct StopOnDrop(Activity);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Counters {
    fn bump(counter: &AtomicU64) {
        Self::add(counter, 1);
    }

    fn add(counter: &AtomicU64, amount: u64) {
        counter.fetch_add(amount, Ordering::Relaxed);
    }

    fn snapshot(&self) -> IngestStats {
        let get = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        IngestStats {
            connections: get(&self.connections),
            batches: get(&self.batches),
            events: get(&self.events),
            rejected_too_long: get(&self.rejected_too_long),
            rejected_invalid: get(&self.rejected_invalid),
            store_errors: get(&self.store_errors),
            batches_lost: get(&self.batches_lost),
            on_change_panics: get(&self.on_change_panics),
            stalled: get(&self.stalled),
            responses: get(&self.responses),
            requests_dropped: get(&self.requests_dropped),
        }
    }
}

/// Why the ingest server could not start.
#[derive(Debug)]
pub enum IngestError {
    /// Another Nakama already owns the socket. Not a failure: the second instance should exit.
    AlreadyRunning {
        /// The socket the other instance listens on.
        socket_path: PathBuf,
    },
    /// Something other than a socket is at the socket path. It is left in place.
    SocketPathOccupied {
        /// The socket path.
        path: PathBuf,
    },
    /// The socket's directory, the lock file or a socket that could not be removed belongs to
    /// another user.
    NotOwned {
        /// The file or directory.
        path: PathBuf,
        /// Its owner's user id.
        owner: u32,
    },
    /// A file or directory could not be created, locked, inspected or bound.
    Io {
        /// What was being done, such as "binding the socket".
        action: &'static str,
        /// The file or directory involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The database could not be opened.
    Store(StoreError),
}

impl IngestError {
    fn io(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::Io {
            action,
            path,
            source,
        }
    }
}

impl fmt::Display for IngestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRunning { socket_path } => write!(
                formatter,
                "another Nakama is already listening on {}",
                socket_path.display()
            ),
            Self::SocketPathOccupied { path } => write!(
                formatter,
                "{} exists and is not a socket; it was left in place",
                path.display()
            ),
            Self::NotOwned { path, owner } => write!(
                formatter,
                "{} belongs to user {owner}, not to the user Nakama runs as",
                path.display()
            ),
            Self::Io {
                action,
                path,
                source,
            } => write!(formatter, "{action} {} failed: {source}", path.display()),
            Self::Store(error) => write!(formatter, "opening the database failed: {error}"),
        }
    }
}

impl std::error::Error for IngestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Store(error) => Some(error),
            Self::AlreadyRunning { .. }
            | Self::SocketPathOccupied { .. }
            | Self::NotOwned { .. } => None,
        }
    }
}
