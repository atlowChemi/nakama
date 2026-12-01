//! The ingest server (ING-3) inside the app: where it listens, the single-instance exit, and its
//! start and stop.
//!
//! [`bind`] runs before Tauri builds anything, so a second instance exits before it opens a
//! window. [`start`] runs the server on Tauri's async runtime, and [`Running::stop`] shuts it down
//! when the app exits, after every batch already received is committed.

use std::ffi::OsString;
use std::sync::Mutex;

use nakama_core::ingest::{IngestConfig, IngestError, IngestServer, IngestStats};
use nakama_core::reducer::SessionState;
use nakama_schema::SessionKey;
use tauri::async_runtime::{self, JoinHandle};
use tokio::sync::oneshot;

/// Environment variable that overrides the socket path, in debug builds only. The same variable
/// points the hook helper at the same socket.
///
/// Release builds ignore it, so a variable a developer exported can never move the real app's
/// socket.
#[cfg(debug_assertions)]
pub const SOCKET_PATH_ENV: &str = "NAKAMA_SOCKET";

/// Environment variable that overrides the support directory holding the database, in debug
/// builds only. Release builds ignore it.
#[cfg(debug_assertions)]
pub const DATA_DIR_ENV: &str = "NAKAMA_DATA_DIR";

/// Where the server listens and stores: the real paths (spec question Q6), or, in debug builds
/// only, the paths in [`SOCKET_PATH_ENV`] and [`DATA_DIR_ENV`] when they are set. `None` when a
/// path depends on a home directory that is unknown.
pub fn config() -> Option<IngestConfig> {
    config_from(|name| std::env::var_os(name))
}

/// [`config`], reading the environment through `env`.
fn config_from(env: impl Fn(&str) -> Option<OsString>) -> Option<IngestConfig> {
    // Release builds read no override.
    #[cfg(not(debug_assertions))]
    let _ = env;
    #[cfg(debug_assertions)]
    {
        use std::path::PathBuf;

        let set = |name| {
            env(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let socket_path = set(SOCKET_PATH_ENV);
        let database_path =
            set(DATA_DIR_ENV).map(|dir| dir.join(nakama_core::store::DATABASE_FILE));
        if socket_path.is_some() || database_path.is_some() {
            let mut config = IngestConfig::new(
                socket_path.or_else(nakama_core::ingest::default_socket_path)?,
                database_path.or_else(nakama_core::store::default_path)?,
            );
            config.retention = Some(nakama_core::retention::RetentionConfig::default());
            config.liveness = Some(nakama_core::liveness::LivenessConfig::default());
            return Some(config);
        }
    }
    IngestConfig::default_paths()
}

/// The outcome of [`bind`].
#[derive(Debug)]
pub enum Startup {
    /// The server is bound and ready to [`start`].
    Bound(IngestServer),
    /// Another Nakama owns the socket: this instance should exit.
    AlreadyRunning,
    /// The server could not start; the reason is logged. The app runs without it.
    Unavailable,
}

/// Binds the server, before the app builds its windows.
pub fn bind(config: Option<IngestConfig>) -> Startup {
    let Some(config) = config else {
        tracing::error!("the home directory is unknown: not listening for agent events");
        return Startup::Unavailable;
    };
    match IngestServer::bind(&config) {
        Ok(server) => Startup::Bound(server),
        Err(IngestError::AlreadyRunning { socket_path }) => {
            tracing::info!(
                socket = %socket_path.display(),
                "another Nakama is already running; exiting"
            );
            Startup::AlreadyRunning
        }
        Err(error) => {
            tracing::error!(%error, "the ingest server could not start: sessions will not update");
            Startup::Unavailable
        }
    }
}

/// A running server: how to tell it to stop, and its task.
type Handle = (
    oneshot::Sender<()>,
    JoinHandle<std::io::Result<IngestStats>>,
);

/// The running server, kept in Tauri's state until the app exits.
#[derive(Debug)]
pub struct Running {
    server: Mutex<Option<Handle>>,
}

/// Starts accepting connections on Tauri's async runtime. `on_change` gets the new state of the
/// sessions each committed batch changed, and `on_removed` the sessions retention deleted, on the
/// store thread, in commit order: both must return quickly, since the next batch waits for them,
/// and must not panic (release builds abort).
pub fn start(
    mut server: IngestServer,
    on_change: impl FnMut(Vec<SessionState>) + Send + 'static,
    on_removed: impl FnMut(Vec<SessionKey>) + Send + 'static,
) -> Running {
    server.on_removed(on_removed);
    let (stop, stopped) = oneshot::channel::<()>();
    let task = async_runtime::spawn(server.run(on_change, async move {
        // Either a stop request or the sender dropped: shut down.
        let _ = stopped.await;
    }));
    Running {
        server: Mutex::new(Some((stop, task))),
    }
}

impl Running {
    /// Shuts the server down and waits until every batch it received is committed. Blocks; call
    /// it once, when the app exits. Later calls do nothing.
    pub fn stop(&self) {
        let server = self
            .server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some((stop, task)) = server else {
            return;
        };
        // The server may already have stopped on an error; it was logged then.
        let _ = stop.send(());
        match async_runtime::block_on(task) {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::error!(%error, "the ingest server failed"),
            Err(error) => tracing::error!(%error, "the ingest server task failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use nakama_core::liveness::LivenessConfig;
    use nakama_core::retention::RetentionConfig;
    use nakama_core::store::Store;
    use nakama_schema::framing::encode_batch;
    use nakama_schema::{
        Batch, EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey, Source,
        Timestamp, TurnStarted,
    };
    use tempfile::TempDir;

    use super::*;

    fn test_config(dir: &Path) -> IngestConfig {
        IngestConfig::new(dir.join("nakama.sock"), dir.join("data/nakama.db"))
    }

    fn session() -> SessionKey {
        SessionKey {
            source: Source::ClaudeCode,
            id: "s1".to_owned(),
        }
    }

    #[test]
    fn without_overrides_the_real_paths_are_used() {
        let config = config_from(|_| None).expect("home directory");
        assert_eq!(Some(&config), IngestConfig::default_paths().as_ref());
        assert_eq!(config.retention, Some(RetentionConfig::default()));
        assert_eq!(config.liveness, Some(LivenessConfig::default()));
        assert!(config.socket_path.ends_with(".nakama/nakama.sock"));
        assert!(
            config
                .database_path
                .ends_with("Library/Application Support/dev.atlow.nakama/nakama.db")
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    fn debug_builds_read_the_overrides() {
        let config = config_from(|name| match name {
            SOCKET_PATH_ENV => Some("/tmp/test/nakama.sock".into()),
            DATA_DIR_ENV => Some("/tmp/test/data".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.socket_path, Path::new("/tmp/test/nakama.sock"));
        assert_eq!(config.database_path, Path::new("/tmp/test/data/nakama.db"));
        assert_eq!(config.liveness, Some(LivenessConfig::default()));

        // One override alone keeps the other path real; an empty one counts as unset.
        let config =
            config_from(|name| (name == SOCKET_PATH_ENV).then(|| "/tmp/test/nakama.sock".into()))
                .unwrap();
        assert_eq!(
            Some(config.database_path),
            nakama_core::store::default_path()
        );
        assert_eq!(
            config_from(|_| Some(OsString::new())),
            IngestConfig::default_paths()
        );
    }

    #[test]
    fn a_second_instance_is_told_to_exit() {
        let dir = TempDir::new().unwrap();
        let first = bind(Some(test_config(dir.path())));
        assert!(matches!(first, Startup::Bound(_)), "{first:?}");
        let second = bind(Some(test_config(dir.path())));
        assert!(matches!(second, Startup::AlreadyRunning), "{second:?}");
        assert!(matches!(bind(None), Startup::Unavailable));
    }

    #[test]
    fn a_started_server_stores_batches_and_stops_cleanly() {
        let dir = TempDir::new().unwrap();
        let config = test_config(dir.path());
        let Startup::Bound(server) = bind(Some(config.clone())) else {
            panic!("bind failed");
        };
        let running = start(server, |_| {}, |_| {});

        let event = SessionEvent {
            schema_version: SCHEMA_VERSION,
            id: "e1".to_owned(),
            timestamp: Timestamp::from_micros(1),
            session: session(),
            tool: ReportingTool::ClaudeCode,
            pid: None,
            cwd: None,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
            body: EventBody::TurnStarted(TurnStarted::default()),
        };
        let mut stream = UnixStream::connect(&config.socket_path).unwrap();
        stream
            .write_all(&encode_batch(&Batch::from(event)).unwrap())
            .unwrap();
        drop(stream);

        running.stop();
        running.stop();
        assert!(!config.socket_path.exists());
        let events = Store::open(&config.database_path)
            .unwrap()
            .events(&session())
            .unwrap();
        assert_eq!(events.len(), 1);
    }
}
