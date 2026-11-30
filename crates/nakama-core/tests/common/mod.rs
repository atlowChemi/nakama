//! Shared helpers for the ingest server tests.
//!
//! Every server runs in its own temporary directory: no test touches `~/.nakama` or the real
//! support directory.

#![allow(
    dead_code,
    reason = "each test binary uses a different part of these helpers"
)]

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nakama_core::ingest::{IngestConfig, IngestServer, IngestStats};
use nakama_core::reducer::SessionState;
use nakama_core::store::Store;
use nakama_schema::framing::encode_batch;
use nakama_schema::{
    Batch, EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey, Source, Timestamp,
    TurnStarted,
};
use tokio::sync::oneshot;

/// Text that must never reach a log line.
pub const SECRET: &str = "SECRET-PROMPT-TEXT";

pub fn config(dir: &Path) -> IngestConfig {
    let mut config = IngestConfig::new(
        // Nested, so the test sees the server create the directory.
        dir.join("home/.nakama/nakama.sock"),
        dir.join("support/nakama.db"),
    );
    // Every producer has closed its connection before shutdown, so waiting is bounded.
    config.shutdown_grace = None;
    config
}

pub fn key(session: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: session.to_owned(),
    }
}

pub fn event(session: &str, id: &str, micros: u64) -> SessionEvent {
    event_with(session, id, micros, None)
}

pub fn event_with(session: &str, id: &str, micros: u64, preview: Option<String>) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: key(session),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/work/project".to_owned()),
        project_dir: Some("/work/project".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::TurnStarted(TurnStarted {
            prompt_preview: preview,
            ..TurnStarted::default()
        }),
    }
}

pub fn line(event: SessionEvent) -> Vec<u8> {
    encode_batch(&Batch::from(event)).expect("encode")
}

/// Connects, writes `bytes` and closes, as the hook helper does for each event.
pub fn send(socket: &Path, bytes: &[u8]) {
    let mut stream = UnixStream::connect(socket).expect("connect");
    stream.write_all(bytes).expect("write");
}

/// How long [`connect_retrying`] keeps trying before it fails the test. Only a dead server takes
/// anywhere near this long; it turns a hang into a failure.
const CONNECT_RETRY_LIMIT: Duration = Duration::from_secs(10);

/// Connects, retrying while the kernel refuses the connection, and returns the stream and how
/// many times it was refused. Panics after [`CONNECT_RETRY_LIMIT`].
///
/// macOS refuses a connect at once, instead of waiting, while 128 connections
/// (`kern.ipc.somaxconn`) are queued and not yet accepted. Producers in a tight loop can get that
/// far ahead of the accept loop for a moment, however fast it is.
pub fn connect_retrying(socket: &Path) -> (UnixStream, u64) {
    let begun = Instant::now();
    let mut refused = 0;
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => return (stream, refused),
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                refused += 1;
                assert!(
                    begun.elapsed() < CONNECT_RETRY_LIMIT,
                    "the server refused {refused} connects over {CONNECT_RETRY_LIMIT:?}: is it \
                     still accepting?"
                );
                std::thread::yield_now();
            }
            Err(error) => panic!("connect: {error}"),
        }
    }
}

/// Like [`send`], but retries while the kernel refuses the connection ([`connect_retrying`]).
/// Returns how many times it was refused.
pub fn send_retrying(socket: &Path, bytes: &[u8]) -> u64 {
    let (mut stream, refused) = connect_retrying(socket);
    stream.write_all(bytes).expect("write");
    refused
}

/// A server running on its own Tokio runtime.
pub struct Running {
    pub runtime: tokio::runtime::Runtime,
    pub task: tokio::task::JoinHandle<std::io::Result<IngestStats>>,
    pub shutdown: oneshot::Sender<()>,
    pub socket: PathBuf,
    pub database: PathBuf,
    pub changes: Arc<Mutex<Vec<SessionState>>>,
}

pub fn start(config: &IngestConfig) -> Running {
    start_with(config, |_| {})
}

/// Like [`start`], also calling `on_change` after the server's own bookkeeping of each change.
pub fn start_with(
    config: &IngestConfig,
    on_change: impl FnMut(&[SessionState]) + Send + 'static,
) -> Running {
    start_server(IngestServer::bind(config).expect("bind"), config, on_change)
}

/// Like [`start_with`], for a server already bound with `config` (and set up further).
pub fn start_server(
    server: IngestServer,
    config: &IngestConfig,
    mut on_change: impl FnMut(&[SessionState]) + Send + 'static,
) -> Running {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let (shutdown, stop) = oneshot::channel::<()>();
    let changes = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&changes);
    let task = runtime.spawn(server.run(
        move |changed: Vec<SessionState>| {
            seen.lock()
                .expect("changes")
                .extend(changed.iter().cloned());
            on_change(&changed);
        },
        async move {
            let _ = stop.await;
        },
    ));
    Running {
        runtime,
        task,
        shutdown,
        socket: config.socket_path.clone(),
        database: config.database_path.clone(),
        changes,
    }
}

impl Running {
    /// Shuts the server down and returns its stats, once every queued batch is committed.
    pub fn stop(self) -> (IngestStats, Vec<SessionState>) {
        self.shutdown.send(()).expect("server still running");
        let stats = self
            .runtime
            .block_on(self.task)
            .expect("server task")
            .expect("server");
        let changes = std::mem::take(&mut *self.changes.lock().expect("changes"));
        (stats, changes)
    }
}

pub fn stored_ids(database: &Path, session: &str) -> Vec<String> {
    Store::open(database)
        .expect("open")
        .events(&key(session))
        .expect("events")
        .into_iter()
        .map(|event| event.id)
        .collect()
}

pub fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}
