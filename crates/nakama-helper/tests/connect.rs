//! PRD 05 AC-8 end to end: after Connect, Claude Code's hook commands reach Nakama and sessions
//! land, with no further steps.
//!
//! Connect runs the real installer (INS-2) into a temporary home, with the real `nakama` helper.
//! The test then runs the hook commands Connect wrote into `settings.json` exactly as Claude Code
//! runs a shell-form entry (`sh -c '<command>'`, the hook payload on stdin), through the guard
//! script and the helper, against the real ingest server (ING-3) on a socket in the same
//! temporary directory. Nothing touches the real `~/.claude`, `~/.nakama` or support directory:
//! `HOME` and `NAKAMA_SOCKET` point into the temporary directory, which debug builds honour.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nakama_core::ingest::{IngestConfig, IngestServer};
use nakama_core::installer::{Action, Integration, Paths};
use nakama_core::reducer::SessionState;
use nakama_core::store::Store;
use serde_json::Value;

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude-code");

/// A temporary directory, removed on drop. Kept short: Unix socket paths are limited to 104 bytes.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "nkc-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The ingest server on its own thread and runtime, as the app runs it.
struct Server {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
    changes: mpsc::Receiver<Vec<SessionState>>,
}

impl Server {
    fn start(config: &IngestConfig) -> Self {
        let server = IngestServer::bind(config).unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let (sender, changes) = mpsc::channel();
        let thread = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let on_change = move |states: Vec<SessionState>| {
                let _ = sender.send(states);
            };
            runtime
                .block_on(server.run(on_change, async move {
                    let _ = stopped.await;
                }))
                .unwrap();
        });
        Self {
            stop: Some(stop),
            thread: Some(thread),
            changes,
        }
    }

    /// Waits for a committed batch that changed the session `id`.
    fn wait_for(&self, id: &str) -> SessionState {
        loop {
            let states = self
                .changes
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|_| panic!("session {id} never landed"));
            if let Some(state) = states.into_iter().find(|s| s.key().id == id) {
                return state;
            }
        }
    }

    /// Shuts down after committing everything received.
    fn stop(mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}

/// The shell command of Nakama's handler for `event` in `settings`.
fn hook_command(settings: &Value, event: &str) -> String {
    settings["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap())
        .filter_map(|handler| handler["command"].as_str())
        .find(|command| command.contains("/.nakama/bin/nakama-hook"))
        .unwrap_or_else(|| panic!("no Nakama hook for {event}"))
        .to_owned()
}

/// Runs a hook command as Claude Code runs a shell-form entry, with `payload` on stdin.
fn run_hook(command: &str, payload: &str, home: &Path, socket: &Path) {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .env_clear()
        .env("HOME", home)
        .env("NAKAMA_SOCKET", socket)
        // The debug helper on a loaded machine can miss the real time budgets and drop the event.
        .env("NAKAMA_HOOK_DEADLINE_MS", "30000")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(payload.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{command}: {output:?}");
    assert!(output.stderr.is_empty(), "{command}: {output:?}");
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

/// AC-8: after Connect, a new session (`SessionStart`) appears, and a session that was already
/// running before Connect appears from its next event (here a `Stop`), with no further steps.
#[test]
fn after_connect_new_and_running_sessions_land() {
    let dir = TempDir::new();
    let home = dir.0.join("home");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let paths = Paths::for_home(&home, PathBuf::from(BINARY));
    let integration = Integration::claude_code(&paths, None);
    let plan = integration.plan(Action::Connect).unwrap();
    integration.apply(&plan).unwrap();

    let socket = dir.0.join("nakama.sock");
    let database = dir.0.join("nakama.db");
    let server = Server::start(&IngestConfig::new(socket.clone(), database.clone()));

    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(paths.claude_settings()).unwrap()).unwrap();

    let started = fixture("SessionStart.json");
    let new_id = serde_json::from_str::<Value>(&started).unwrap()["session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    run_hook(
        &hook_command(&settings, "SessionStart"),
        &started,
        &home,
        &socket,
    );
    server.wait_for(&new_id);

    let running_id = "00000000-0000-4000-8000-0000000000aa";
    let stop = fixture("Stop.json").replace(&new_id, running_id);
    run_hook(&hook_command(&settings, "Stop"), &stop, &home, &socket);
    server.wait_for(running_id);

    server.stop();
    let ids: Vec<String> = Store::open(&database)
        .unwrap()
        .sessions()
        .unwrap()
        .iter()
        .map(|s| s.key().id.clone())
        .collect();
    assert!(ids.contains(&new_id), "{ids:?}");
    assert!(ids.contains(&running_id.to_owned()), "{ids:?}");
}
