//! Spec question Q33 as a test: a 16 MiB `PostToolUse` written through a pipe, as Claude Code
//! writes it, 50 runs under load, every event delivered.
//!
//! Before HKH-8 every hook had 150 ms to read stdin, and moving 16 MiB through a pipe on a loaded
//! machine sometimes took longer: 4 to 5 of 50 events were lost (release build). Async hooks now
//! have 5 s. The test runs with the real budgets, not stretched, and with one busy thread per core
//! for load, as in the Q33 measurement.
//!
//! Its own test binary: the load would skew the timing tests in `tests/hook.rs`.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::Message;
use nakama_schema::framing::BatchReader;

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const RUNS: usize = 50;

/// A temporary directory, removed on drop. Kept short: Unix socket paths are limited to 104 bytes.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("nkl-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One busy thread per core until dropped.
struct Load {
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Load {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let cores = thread::available_parallelism().map_or(4, usize::from);
        let threads = (0..cores)
            .map(|_| {
                let stop = Arc::clone(&stop);
                thread::spawn(move || {
                    let mut spin = 0_u64;
                    while !stop.load(Ordering::Relaxed) {
                        spin = std::hint::black_box(spin.wrapping_add(1));
                    }
                })
            })
            .collect();
        Self { stop, threads }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// A `Write` of just over 8 MiB: its content travels twice, so the payload is over 16 MiB.
fn payload(run: usize) -> String {
    let content = "PRIVATE-content\n".repeat(8 * 1024 * 1024 / 17 + 1024);
    let payload = format!(
        r#"{{"session_id":"session-{run}","cwd":"/work","hook_event_name":"PostToolUse","tool_name":"Write","tool_input":{{"file_path":"/work/big.txt","content":{content:?}}},"tool_response":{{"type":"create","filePath":"/work/big.txt","content":{content:?}}},"tool_use_id":"toolu_1"}}"#
    );
    assert!(payload.len() > 16 * 1024 * 1024);
    payload
}

/// Accepts connections until the test ends and sends back each one's session id.
fn session_listener(socket: &PathBuf) -> mpsc::Receiver<String> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut bytes = Vec::new();
            stream.unwrap().read_to_end(&mut bytes).unwrap();
            for batch in BatchReader::new(bytes.as_slice()) {
                for message in batch.unwrap().messages {
                    let Message::SessionEvent(event) = message;
                    assert_eq!(event.body.kind(), "tool.finished");
                    if sender.send(event.session.id).is_err() {
                        return;
                    }
                }
            }
        }
    });
    receiver
}

/// Runs the helper once so no measured run pays for macOS checking a new binary, which can take
/// seconds under load and happens before the helper's own budgets start.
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

#[test]
fn sixteen_mib_post_tool_use_is_delivered_every_time_under_load() {
    let dir = TempDir::new();
    let socket = dir.0.join("nakama.sock");
    let received = session_listener(&socket);
    warm_up();
    let _load = Load::start();

    let mut slowest = Duration::ZERO;
    let mut lost = Vec::new();
    for run in 0..RUNS {
        let payload = payload(run);
        let started = Instant::now();
        let mut child = Command::new(BINARY)
            .args(["hook", "PostToolUse"])
            .env_clear()
            .env("HOME", &dir.0)
            .env("NAKAMA_SOCKET", &socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        // The helper may give up and close its end; a broken pipe is then the loss itself.
        let _ = stdin.write_all(payload.as_bytes());
        drop(stdin);
        assert_eq!(child.wait().unwrap().code(), Some(0));
        slowest = slowest.max(started.elapsed());
        match received.recv_timeout(Duration::from_secs(5)) {
            Ok(id) => assert_eq!(id, format!("session-{run}")),
            Err(_) => lost.push(run),
        }
    }
    println!(
        "{} of {RUNS} delivered; slowest run {slowest:?}",
        RUNS - lost.len()
    );
    assert!(lost.is_empty(), "lost runs {lost:?}");
}
