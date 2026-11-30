//! HKH-7: a burst of hook runs larger than the socket's accept backlog still delivers every event.
//!
//! macOS caps a socket's accept backlog at 128 (`kern.ipc.somaxconn`). Once that many connections
//! wait to be accepted, the next `connect` fails at once with `ECONNREFUSED`, although the app is
//! alive. The helper retries it within its connect budget.
//!
//! The test runs [`HELPERS`] real helper processes against the real ingest server (ING-3). Each
//! helper blocks on its stdin until every one has started, so they all connect within a few
//! milliseconds of each other, and the server starts accepting only once the test has seen a
//! connect refused, so the backlog is known to be full. Every event must still land.
//!
//! The helpers run with their real budgets, nothing stretched. `SessionStart` is an async hook
//! (Q33): its 500 ms connect budget is what the refused helpers retry within, and its 5 s stdin
//! budget is what lets the first helpers wait while the rest start. Without the retry, about half
//! the events are lost (128 of 256 when the test was written).
//!
//! The async connect budget was raised from 100 ms to 500 ms for this burst: with 100 ms, a CI
//! runner landed 217 of 256, and eight copies at once on a 16-core Mac (2,048 helper processes,
//! load average 110 to 250) lost events in 1 to 2 runs of 100. With 500 ms, eight copies at once
//! with up to 32 busy loops (load average about 150) passed 100 of 100.
//!
//! Its own test binary: it spawns hundreds of processes, which would hold copies of other tests'
//! descriptors (see the ING-3 tests).

use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nakama_core::ingest::{IngestConfig, IngestServer};
use nakama_core::reducer::SessionState;

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");

/// Helper processes in the burst: twice the backlog.
const HELPERS: usize = 256;

/// A temporary directory, removed on drop. Kept short: Unix socket paths are limited to 104 bytes.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("nkb-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the helper once so the burst does not pay for macOS checking a new binary, which happens
/// before the helper's own budgets start and would spread the burst out.
fn warm_up() {
    let status = Command::new(BINARY)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
}

fn spawn_helper(home: &PathBuf, socket: &PathBuf) -> Child {
    Command::new(BINARY)
        .args(["hook", "SessionStart"])
        .env_clear()
        .env("HOME", home)
        .env("NAKAMA_SOCKET", socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Waits until the helpers have filled the backlog: a probe connect is refused.
///
/// Probes are a few milliseconds apart, well inside the helpers' 500 ms connect budget, and few
/// enough that the helpers, not the probes, fill the backlog. A probe that gets in is kept, so it
/// holds its place in the backlog; the server accepts it later and reads end of stream.
fn wait_until_backlog_is_full(socket: &PathBuf) -> Vec<UnixStream> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut held = Vec::new();
    loop {
        thread::sleep(Duration::from_millis(10));
        match UnixStream::connect(socket) {
            Ok(stream) => held.push(stream),
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => return held,
            Err(error) => panic!("connect: {error}"),
        }
        assert!(Instant::now() < deadline, "the backlog never filled");
    }
}

#[test]
fn a_burst_larger_than_the_backlog_delivers_every_event() {
    let dir = TempDir::new();
    let home = dir.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let socket = dir.0.join("nakama.sock");
    let config = IngestConfig::new(socket.clone(), dir.0.join("nakama.db"));
    // Bound and listening, but not accepting until `run`.
    let server = IngestServer::bind(&config).unwrap();
    // The server's thread and runtime are ready before the burst, so starting it is one message.
    let (start, started) = mpsc::channel::<()>();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (sender, changes) = mpsc::channel::<Vec<SessionState>>();
    let server = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        started.recv().unwrap();
        let stats = runtime
            .block_on(server.run(
                move |states| {
                    let _ = sender.send(states);
                },
                async move {
                    let _ = stopped.await;
                },
            ))
            .unwrap();
        println!("{stats:?}");
    });

    warm_up();
    let mut helpers: Vec<Child> = (0..HELPERS).map(|_| spawn_helper(&home, &socket)).collect();
    // Release them all at once.
    for (index, helper) in helpers.iter_mut().enumerate() {
        let payload = format!(
            r#"{{"session_id":"burst-{index}","cwd":"/work","hook_event_name":"SessionStart","source":"startup"}}"#
        );
        let mut stdin = helper.stdin.take().unwrap();
        stdin.write_all(payload.as_bytes()).unwrap();
    }
    let held = wait_until_backlog_is_full(&socket);
    // The refused helpers are retrying now, inside their 500 ms connect budget.
    start.send(()).unwrap();
    drop(held);

    for helper in &mut helpers {
        assert_eq!(helper.wait().unwrap().code(), Some(0));
    }
    let mut landed = HashSet::new();
    while landed.len() < HELPERS {
        match changes.recv_timeout(Duration::from_secs(10)) {
            Ok(states) => landed.extend(states.into_iter().map(|state| state.key().id.clone())),
            Err(_) => break,
        }
    }
    let _ = stop.send(());
    server.join().unwrap();
    println!("{} of {HELPERS} events landed", landed.len());
    assert_eq!(landed.len(), HELPERS);
}
