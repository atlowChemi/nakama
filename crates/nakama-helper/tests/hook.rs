//! Runs the built `nakama` binary in hook mode (PRD 04 AC-3, AC-4).
//!
//! Every run clears the environment and points `HOME` and `NAKAMA_SOCKET` at a temporary
//! directory, so no test touches the user's real `~/.nakama` or `~/.claude`. `NAKAMA_SOCKET` is
//! honoured only by debug builds, which is what `cargo test` builds.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::framing::BatchReader;
use nakama_schema::{EventBody, Message, Source};

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const PAYLOAD: &str = r#"{"session_id":"session-1","cwd":"/work","hook_event_name":"Stop"}"#;

/// AC-3: with no socket present.
const NO_SOCKET_BUDGET: Duration = Duration::from_millis(50);
/// AC-3: with a socket that accepts but never reads.
const STUCK_SOCKET_BUDGET: Duration = Duration::from_millis(500);

/// Held while a helper runs. Helpers spawned concurrently from several test threads can inherit
/// each other's stdout and stderr pipes on macOS, so `wait_with_output` would wait for an unrelated
/// helper and the timings would measure the wrong process. One helper at a time keeps them honest.
static ONE_HELPER_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_helper_at_a_time() -> MutexGuard<'static, ()> {
    ONE_HELPER_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A temporary directory, removed on drop. Kept short: Unix socket paths are limited to 104 bytes.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "nkh-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn socket(&self) -> PathBuf {
        self.0.join("nakama.sock")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The helper with a clean environment: `HOME` is `home`, and `NAKAMA_SOCKET` is `socket` if given.
fn helper(args: &[&str], home: &Path, socket: Option<&Path>) -> Command {
    let mut command = Command::new(BINARY);
    command
        .args(args)
        .env_clear()
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(socket) = socket {
        command.env("NAKAMA_SOCKET", socket);
    }
    command
}

/// Runs `command` with `stdin` written and closed; returns its output and how long it ran.
fn run(mut command: Command, stdin: &[u8]) -> (Output, Duration) {
    let _guard = one_helper_at_a_time();
    let started = Instant::now();
    let mut child = command.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    // The helper may exit without reading everything; a broken pipe is fine.
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    (output, started.elapsed())
}

/// Asserts the helper exited 0 and printed nothing (AC-4).
fn assert_silent_success(output: &Output) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "exit status: {:?}",
        output.status
    );
    assert!(
        output.stdout.is_empty(),
        "stdout: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Runs the helper once so the first timed run does not pay for macOS checking a new binary.
fn warm_up() {
    let dir = TempDir::new();
    let (output, _) = run(helper(&[], &dir.0, None), b"");
    assert_silent_success(&output);
}

/// A listener that accepts one connection and sends back everything it read until end of stream.
fn reading_listener(socket: &Path) -> mpsc::Receiver<Vec<u8>> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        sender.send(bytes).unwrap();
    });
    receiver
}

/// Asserts no client connected to `listener` (nothing was sent).
fn assert_no_connection(listener: &UnixListener) {
    listener.set_nonblocking(true).unwrap();
    match listener.accept() {
        Err(error) if error.kind() == ErrorKind::WouldBlock => {}
        other => panic!("expected no connection, got {other:?}"),
    }
}

#[test]
fn no_socket_exits_quickly() {
    warm_up();
    let dir = TempDir::new();
    // The default path, `$HOME/.nakama/nakama.sock`, does not exist in the temporary home.
    // AC-3 says "under 50 ms"; this checks the fastest of three runs, so one run delayed by a busy
    // CI machine (scheduling, not the helper) does not fail the build. A helper that is slow on
    // this path is slow on every run and still fails.
    let mut fastest = Duration::MAX;
    for _ in 0..3 {
        let (output, elapsed) = run(helper(&["hook", "Stop"], &dir.0, None), PAYLOAD.as_bytes());
        assert_silent_success(&output);
        fastest = fastest.min(elapsed);
    }
    println!("no socket: fastest of 3 runs {fastest:?}");
    assert!(fastest < NO_SOCKET_BUDGET, "took {fastest:?}");
}

#[test]
fn default_socket_path_receives_one_batch() {
    let home = TempDir::new();
    let nakama_dir = home.0.join(".nakama");
    std::fs::create_dir(&nakama_dir).unwrap();
    let received = reading_listener(&nakama_dir.join("nakama.sock"));
    // No `NAKAMA_SOCKET`: the helper must find `$HOME/.nakama/nakama.sock` itself (Q6).
    let (output, _) = run(helper(&["hook", "Stop"], &home.0, None), PAYLOAD.as_bytes());
    assert_silent_success(&output);

    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    let batches: Vec<_> = BatchReader::new(bytes.as_slice())
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(batches.len(), 1);
    let [Message::SessionEvent(event)] = batches[0].messages.as_slice() else {
        panic!("expected one message: {batches:?}");
    };
    assert_eq!(event.session.id, "session-1");
}

#[test]
fn stale_socket_file_exits_quickly() {
    warm_up();
    let dir = TempDir::new();
    let socket = dir.socket();
    // A socket file nobody listens on: connecting is refused.
    drop(UnixListener::bind(&socket).unwrap());
    let (output, elapsed) = run(
        helper(&["hook", "Stop"], &dir.0, Some(&socket)),
        PAYLOAD.as_bytes(),
    );
    assert_silent_success(&output);
    println!("refused: {elapsed:?}");
    assert!(elapsed < STUCK_SOCKET_BUDGET, "took {elapsed:?}");
}

#[test]
fn socket_that_never_reads_exits_within_budget() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let held = thread::spawn(move || {
        // Accept and hold the connection without reading.
        let (stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(1));
        drop(stream);
    });
    let (output, elapsed) = run(
        helper(&["hook", "Stop"], &dir.0, Some(&socket)),
        PAYLOAD.as_bytes(),
    );
    assert_silent_success(&output);
    println!("accepts, never reads: {elapsed:?}");
    assert!(elapsed < STUCK_SOCKET_BUDGET, "took {elapsed:?}");
    held.join().unwrap();
}

#[test]
fn full_socket_buffer_exits_within_budget() {
    let dir = TempDir::new();
    let socket = dir.socket();
    // Bound but never accepted or read: connecting succeeds through the backlog, and a batch far
    // larger than the socket buffers blocks the write until the write timeout.
    let _listener = UnixListener::bind(&socket).unwrap();
    let payload = format!(
        r#"{{"session_id":"session-1","cwd":"{}"}}"#,
        "x".repeat(1024 * 1024)
    );
    let (output, elapsed) = run(
        helper(&["hook", "Stop"], &dir.0, Some(&socket)),
        payload.as_bytes(),
    );
    assert_silent_success(&output);
    println!("write blocked: {elapsed:?}");
    assert!(elapsed < STUCK_SOCKET_BUDGET, "took {elapsed:?}");
}

#[test]
fn stdin_that_never_closes_exits_within_budget() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let guard = one_helper_at_a_time();
    let started = Instant::now();
    let mut child = helper(&["hook", "Stop"], &dir.0, Some(&socket))
        .spawn()
        .unwrap();
    // Keep stdin open for the whole run.
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(br#"{"session_id":"#).unwrap();
    let output = child.wait_with_output().unwrap();
    let elapsed = started.elapsed();
    drop(stdin);
    drop(guard);
    assert_silent_success(&output);
    println!("stdin open: {elapsed:?}");
    assert!(elapsed < STUCK_SOCKET_BUDGET, "took {elapsed:?}");
    assert_no_connection(&listener);
}

#[test]
fn malformed_stdin_exits_silently_and_sends_nothing() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let inputs: [&[u8]; 8] = [
        b"",
        b"not json",
        b"{\"session_id\":",
        b"[]",
        b"null",
        b"{\"cwd\":\"/work\"}",
        b"{\"session_id\":42}",
        &[0xff, 0xfe, 0x00, 0x01],
    ];
    for input in inputs {
        let (output, elapsed) = run(helper(&["hook", "Stop"], &dir.0, Some(&socket)), input);
        assert_silent_success(&output);
        assert!(elapsed < STUCK_SOCKET_BUDGET, "took {elapsed:?}");
    }
    assert_no_connection(&listener);
}

#[test]
fn unknown_or_missing_subcommand_exits_silently() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let invocations: [&[&str]; 5] = [&[], &["hook"], &["unknown"], &["--help"], &["Hook", "Stop"]];
    for args in invocations {
        let (output, elapsed) = run(helper(args, &dir.0, Some(&socket)), PAYLOAD.as_bytes());
        assert_silent_success(&output);
        assert!(elapsed < STUCK_SOCKET_BUDGET, "{args:?} took {elapsed:?}");
    }
    assert_no_connection(&listener);
}

#[test]
fn reading_socket_receives_one_framed_batch() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let mut command = helper(&["hook", "Stop"], &dir.0, Some(&socket));
    command
        .env("CLAUDE_CODE_MESSAGING_SOCKET", "/tmp/inbox.sock")
        .env("CLAUDE_CODE_MESSAGING_TOKEN", "never-forwarded-token");
    let (output, _) = run(command, PAYLOAD.as_bytes());
    assert_silent_success(&output);

    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    // Exactly one line, ending in a newline.
    assert_eq!(bytes.last(), Some(&b'\n'));
    assert!(!bytes[..bytes.len() - 1].contains(&b'\n'));
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(!text.contains("never-forwarded-token"), "{text}");

    let batches: Vec<_> = BatchReader::new(bytes.as_slice())
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(batches.len(), 1);
    let [Message::SessionEvent(event)] = batches[0].messages.as_slice() else {
        panic!("expected one message: {batches:?}");
    };
    assert_eq!(event.session.source, Source::ClaudeCode);
    assert_eq!(event.session.id, "session-1");
    assert_eq!(event.cwd.as_deref(), Some("/work"));
    // The helper's parent is this test process (FR-5).
    assert_eq!(event.pid, Some(std::process::id()));
    assert_eq!(event.inbox_socket.as_deref(), Some("/tmp/inbox.sock"));
    assert_eq!(event.id.len(), 32);
    assert!(matches!(event.body, EventBody::SessionUpdated(_)));
}

#[test]
fn event_ids_differ_between_runs() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let received = reading_listener(&socket);
        let (output, _) = run(
            helper(&["hook", "Stop"], &dir.0, Some(&socket)),
            PAYLOAD.as_bytes(),
        );
        assert_silent_success(&output);
        let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
        let batch = BatchReader::new(bytes.as_slice()).next().unwrap().unwrap();
        let [Message::SessionEvent(event)] = batch.messages.as_slice() else {
            panic!("expected one message: {batch:?}");
        };
        ids.push(event.id.clone());
        std::fs::remove_file(&socket).unwrap();
    }
    assert_ne!(ids[0], ids[1]);
}
