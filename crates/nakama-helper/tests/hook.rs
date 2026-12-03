//! Runs the built `nakama` binary in hook mode (PRD 04 AC-2 to AC-5).
//!
//! Every run clears the environment and points `HOME` and `NAKAMA_SOCKET` at a temporary
//! directory, so no test touches the user's real `~/.nakama` or `~/.claude`. `NAKAMA_SOCKET` is
//! honoured only by debug builds, which is what `cargo test` builds.
//!
//! Tests that wait for an event run the helper through [`delivering`], which stretches its time
//! budgets: the debug build on a loaded machine can miss the real ones and drop the event, which
//! would fail the test for the machine's sake, not the helper's. Tests of the budgets themselves
//! never stretch them.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::framing::BatchReader;
use nakama_schema::{EventBody, Message, ReportingTool, SessionEvent, Source};

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const PAYLOAD: &str = r#"{"session_id":"session-1","cwd":"/work","hook_event_name":"Stop"}"#;

/// AC-3: with no socket present.
const NO_SOCKET_BUDGET: Duration = Duration::from_millis(50);
/// AC-3: with a socket that accepts but never reads.
const STUCK_SOCKET_BUDGET: Duration = Duration::from_millis(500);
/// Q33: an async hook's stdin budget, and its watchdog (`src/deadline.rs`).
const ASYNC_STDIN_BUDGET: Duration = Duration::from_secs(5);
const ASYNC_WATCHDOG: Duration = Duration::from_millis(7_500);
/// Every time budget, in milliseconds, for tests that wait for an event ([`delivering`]).
const DELIVERY_DEADLINE_MS: &str = "30000";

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
///
/// It runs as Claude Code runs a hook: `CLAUDE_PID` is its parent, this test process (PRD 04
/// FR-13). [`not_claude_code`] removes it.
fn helper(args: &[&str], home: &Path, socket: Option<&Path>) -> Command {
    let mut command = Command::new(BINARY);
    command
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("CLAUDE_PID", std::process::id().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(socket) = socket {
        command.env("NAKAMA_SOCKET", socket);
    }
    command
}

/// `script` run by `sh -c`, with `$0` the helper and [`helper`]'s environment: a hook command that
/// does not `exec` the helper.
fn in_shell(script: &str, home: &Path, socket: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", script, BINARY])
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("CLAUDE_PID", std::process::id().to_string())
        .env("NAKAMA_SOCKET", socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// `command` run as another tool runs a hook it imported from Claude Code: no `CLAUDE_PID`.
fn not_claude_code(mut command: Command) -> Command {
    command.env_remove("CLAUDE_PID");
    command
}

/// This test process's inbox socket path, as Claude Code names it: after its PID (FR-14).
fn own_inbox_socket() -> String {
    format!("/tmp/cc-socks/{}.sock", std::process::id())
}

/// `command` with every time budget stretched to [`DELIVERY_DEADLINE_MS`] (debug builds only), so
/// a slow, loaded machine cannot make it drop the event the test waits for.
fn delivering(mut command: Command) -> Command {
    command.env("NAKAMA_HOOK_DEADLINE_MS", DELIVERY_DEADLINE_MS);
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
    let (output, _) = run(
        delivering(helper(&["hook", "Stop"], &home.0, None)),
        PAYLOAD.as_bytes(),
    );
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
fn stale_socket_file_exits_within_budget() {
    warm_up();
    let dir = TempDir::new();
    let socket = dir.socket();
    // A socket file nobody listens on: connecting is refused, and retried as a full backlog would
    // be (HKH-7) until the connect budget runs out.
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

/// Q33: the hooks Claude Code waits for, and hook names nobody knows, still give up on a stdin
/// that never closes at 150 ms, not at the async hooks' 5 s.
#[test]
fn waited_for_hooks_give_up_on_stdin_at_150_ms() {
    warm_up();
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    for hook in [
        "Stop",
        "StopFailure",
        "SessionEnd",
        "PermissionRequest",
        "SomeFutureHook",
    ] {
        let guard = one_helper_at_a_time();
        let started = Instant::now();
        let mut child = helper(&["hook", hook], &dir.0, Some(&socket))
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(br#"{"session_id":"#).unwrap();
        let output = child.wait_with_output().unwrap();
        let elapsed = started.elapsed();
        drop(stdin);
        drop(guard);
        assert_eq!(output.status.code(), Some(0), "{hook}");
        // `PermissionRequest` prints its no-decision answer when its payload never arrives (FR-4).
        let stdout: &[u8] = if hook == "PermissionRequest" {
            b"{}"
        } else {
            b""
        };
        assert_eq!(output.stdout, stdout, "{hook}");
        assert!(output.stderr.is_empty(), "{hook}: {output:?}");
        println!("{hook}, stdin open: {elapsed:?}");
        assert!(
            elapsed >= Duration::from_millis(150),
            "{hook} took {elapsed:?}"
        );
        assert!(elapsed < STUCK_SOCKET_BUDGET, "{hook} took {elapsed:?}");
    }
    assert_no_connection(&listener);
}

/// Q33: an async hook whose stdin never closes gives up at its 5 s stdin budget, inside its 7.5 s
/// watchdog, and sends nothing. Real budgets: stretching them would stretch the watchdog too.
#[test]
fn async_hooks_give_up_on_stdin_within_their_watchdog() {
    warm_up();
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let guard = one_helper_at_a_time();
    let started = Instant::now();
    let mut child = helper(&["hook", "PostToolUse"], &dir.0, Some(&socket))
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(br#"{"session_id":"#).unwrap();
    let output = child.wait_with_output().unwrap();
    let elapsed = started.elapsed();
    drop(stdin);
    drop(guard);
    assert_silent_success(&output);
    println!("PostToolUse, stdin open: {elapsed:?}");
    assert!(elapsed >= ASYNC_STDIN_BUDGET, "took {elapsed:?}");
    assert!(elapsed < ASYNC_WATCHDOG, "took {elapsed:?}");
    assert_no_connection(&listener);
}

/// Q33: an async hook keeps reading a stdin that stays open well past the waited-for hooks'
/// budgets (150 ms stdin, 400 ms watchdog), and sends its event once it closes. Real budgets: the
/// one second it waits is far inside the 5 s stdin budget.
#[test]
fn async_hooks_wait_seconds_for_stdin() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let payload = r#"{"session_id":"session-1","cwd":"/work","hook_event_name":"PostToolUse","tool_name":"Read","tool_input":{"file_path":"/work/a.txt"},"tool_use_id":"toolu_1"}"#;
    let (head, tail) = payload.split_at(20);
    let guard = one_helper_at_a_time();
    let started = Instant::now();
    let mut child = helper(&["hook", "PostToolUse"], &dir.0, Some(&socket))
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(head.as_bytes()).unwrap();
    thread::sleep(Duration::from_secs(1));
    stdin.write_all(tail.as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let elapsed = started.elapsed();
    drop(guard);
    assert_silent_success(&output);
    println!("PostToolUse, stdin open 1 s: {elapsed:?}");

    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(single_event(&bytes).body.kind(), "tool.finished");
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

/// Hooks Nakama does not map (the probe's extra hooks, HKH-P1b, or a hook a newer Claude Code adds)
/// exit 0 at once, print nothing (no decision for `Elicitation`, `PreCompact`, `SubagentStop`, …)
/// and send nothing.
#[test]
fn an_unmapped_hook_exits_silently_without_sending() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    for hook in [
        // No `mcp_server_name`, `agent_id` or `notification_type` in the payload.
        "ElicitationResult",
        "Notification",
        "PostToolBatch",
        "PreCompact",
        "PostCompact",
        "SubagentStart",
        "SubagentStop",
        "SomeFutureHook",
    ] {
        let (output, elapsed) = run(
            helper(&["hook", hook], &dir.0, Some(&socket)),
            PAYLOAD.as_bytes(),
        );
        assert_silent_success(&output);
        assert!(elapsed < STUCK_SOCKET_BUDGET, "{hook} took {elapsed:?}");
    }
    assert_no_connection(&listener);
}

#[test]
fn reading_socket_receives_one_framed_batch() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let mut command = delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket)));
    command
        .env("CLAUDE_CODE_MESSAGING_SOCKET", own_inbox_socket())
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
    assert_eq!(event.inbox_socket, Some(own_inbox_socket()));
    assert_eq!(event.id.len(), 32);
    assert!(matches!(event.body, EventBody::TurnFinished(_)));
}

#[test]
fn event_ids_differ_between_runs() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let received = reading_listener(&socket);
        let (output, _) = run(
            delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket))),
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

/// The one event in the bytes a [`reading_listener`] received.
fn single_event(bytes: &[u8]) -> SessionEvent {
    let batches: Vec<_> = BatchReader::new(bytes).collect::<Result<_, _>>().unwrap();
    assert_eq!(batches.len(), 1);
    let [Message::SessionEvent(event)] = batches[0].messages.as_slice() else {
        panic!("expected one message: {batches:?}");
    };
    event.clone()
}

#[test]
fn pid_is_the_process_that_ran_the_guard() {
    // PRD 04 AC-5: Claude Code runs the hook command through `sh -c`; the guard script `exec`s
    // the helper. The forwarded PID must be the process that ran the command (this test), not
    // the shell or the guard.
    let dir = TempDir::new();
    let socket = dir.socket();
    let guard = dir.0.join("nakama-hook");
    std::fs::write(
        &guard,
        format!("#!/bin/sh\n[ -x '{BINARY}' ] || exit 0\nexec '{BINARY}' hook \"$@\"\n"),
    )
    .unwrap();
    std::fs::set_permissions(&guard, std::fs::Permissions::from_mode(0o755)).unwrap();
    let received = reading_listener(&socket);
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(format!("'{}' Stop", guard.display()))
        .env_clear()
        .env("HOME", &dir.0)
        .env("NAKAMA_SOCKET", &socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (output, _) = run(delivering(command), PAYLOAD.as_bytes());
    assert_silent_success(&output);

    let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(event.pid, Some(std::process::id()));
}

#[test]
fn large_tool_output_never_leaves() {
    // PRD 04 AC-2, end to end: 1 MB of command output becomes an event under 4 KB without it.
    let dir = TempDir::new();
    let socket = dir.socket();
    let output = "PRIVATE-output\n".repeat(70_000);
    let payload = format!(
        r#"{{"session_id":"session-1","cwd":"/work","hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{{"command":"cat big.log"}},"tool_response":{{"stdout":{output:?},"stderr":"","interrupted":false}},"tool_use_id":"toolu_1"}}"#
    );
    assert!(payload.len() > 1024 * 1024);
    let received = reading_listener(&socket);
    let (run_output, _) = run(
        delivering(helper(&["hook", "PostToolUse"], &dir.0, Some(&socket))),
        payload.as_bytes(),
    );
    assert_silent_success(&run_output);

    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(bytes.len() < 4096, "{} bytes", bytes.len());
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
    let event = single_event(&bytes);
    let EventBody::ToolFinished(body) = event.body else {
        panic!("{event:?}");
    };
    assert_eq!(body.tool_name, "Bash");
}

#[test]
fn permission_request_prints_no_decision_on_every_path() {
    // PRD 04 AC-4: `PermissionRequest`'s stdout is exactly `{}` on every path that brings no
    // decision. A readable permission sent to an app that never answers is held (RPL-1); the
    // hold is shortened here to `HOLD`.
    const HOLD: Duration = Duration::from_millis(100);
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let missing = dir.0.join("missing.sock");
    let payload = r#"{"session_id":"session-1","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    let cases: [(&[u8], &Path); 4] = [
        (payload.as_bytes(), &missing),
        (b"not json", &socket),
        (b"", &socket),
        (payload.as_bytes(), &socket),
    ];
    for (stdin, socket) in cases {
        let mut command = helper(&["hook", "PermissionRequest"], &dir.0, Some(socket));
        command.env("NAKAMA_PERMISSION_HOLD_MS", HOLD.as_millis().to_string());
        let (output, elapsed) = run(command, stdin);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, b"{}");
        assert!(output.stderr.is_empty());
        assert!(elapsed < STUCK_SOCKET_BUDGET + HOLD, "took {elapsed:?}");
    }
    // Only the readable payload sent to the listening socket was sent (HKH-3): a permission
    // tied to its call by digest. The socket never reads, so the event is not checked here.
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_ok(), "the valid payload connects");
    assert_no_connection(&listener);
}

/// The attention goes out with a request for the app's decision (RPL-1); with none in the
/// (shortened) hold, `{}`. `tests/permission.rs` checks the hold itself.
#[test]
fn a_permission_request_sends_its_attention_and_prints_no_decision_without_an_answer() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-code");
    let payload = std::fs::read(fixtures.join("PermissionRequest-Bash.json")).unwrap();
    let received = reading_listener(&socket);
    let mut command = delivering(helper(
        &["hook", "PermissionRequest"],
        &dir.0,
        Some(&socket),
    ));
    command.env("NAKAMA_PERMISSION_HOLD_MS", "200");
    let (output, _) = run(command, &payload);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{}");
    assert!(output.stderr.is_empty());
    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
    let batch = BatchReader::new(bytes.as_slice())
        .next()
        .expect("a batch")
        .expect("a valid batch");
    assert!(batch.request.is_some(), "{batch:?}");
    let event = single_event(&bytes);
    let nakama_schema::EventBody::AttentionRequested(body) = event.body else {
        panic!("{event:?}");
    };
    assert!(body.input_digest.is_some());
}

#[test]
fn claude_desktops_mcp_forms_send_nothing() {
    // Claude Desktop declines every MCP form itself (spec question Q47).
    let dir = TempDir::new();
    let socket = dir.socket();
    let listener = UnixListener::bind(&socket).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-code");
    for hook in ["Elicitation", "ElicitationResult"] {
        let payload = std::fs::read(fixtures.join(format!("{hook}.json"))).unwrap();
        let mut command = helper(&["hook", hook], &dir.0, Some(&socket));
        command.env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop");
        let (output, _) = run(command, &payload);
        assert_silent_success(&output);
    }
    assert_no_connection(&listener);
}

#[test]
fn every_mapped_hook_is_silent_and_sends_its_event() {
    let dir = TempDir::new();
    let socket = dir.socket();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-code");
    for (fixture, hook, kind) in [
        ("SessionStart", "SessionStart", "session.started"),
        ("UserPromptSubmit", "UserPromptSubmit", "turn.started"),
        ("PreToolUse-Bash", "PreToolUse", "tool.started"),
        ("PostToolUse", "PostToolUse", "tool.finished"),
        ("PostToolUseFailure", "PostToolUseFailure", "tool.finished"),
        ("Stop", "Stop", "turn.finished"),
        ("StopFailure", "StopFailure", "turn.failed"),
        ("SessionEnd", "SessionEnd", "session.ended"),
        (
            "PreToolUse-AskUserQuestion",
            "PreToolUse",
            "attention.requested",
        ),
        (
            "Notification-permission_prompt",
            "Notification",
            "attention.requested",
        ),
        ("Elicitation", "Elicitation", "attention.requested"),
        (
            "ElicitationResult",
            "ElicitationResult",
            "attention.resolved",
        ),
        ("SubagentStop", "SubagentStop", "session.updated"),
    ] {
        let payload = std::fs::read(fixtures.join(format!("{fixture}.json"))).unwrap();
        let received = reading_listener(&socket);
        let (output, _) = run(
            delivering(helper(&["hook", hook], &dir.0, Some(&socket))),
            &payload,
        );
        assert_silent_success(&output);
        let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            !String::from_utf8_lossy(&bytes).contains("PRIVATE"),
            "{fixture}"
        );
        assert_eq!(single_event(&bytes).body.kind(), kind, "{fixture}");
        std::fs::remove_file(&socket).unwrap();
    }
}

#[test]
fn payload_over_sixteen_mib_still_sends_its_event() {
    // Stdin has no size cap: a `Write` of a large file carries its content twice, and its event
    // must still arrive, small, with nothing private in it. The budgets are stretched
    // ([`delivering`]); `tests/large_payload.rs` checks the real async budget (spec question Q33).
    let dir = TempDir::new();
    let socket = dir.socket();
    // Just over 16 MiB in all.
    let content = "PRIVATE-content\n".repeat(8 * 1024 * 1024 / 17 + 1024);
    let payload = format!(
        r#"{{"session_id":"session-1","cwd":"/work","hook_event_name":"PostToolUse","tool_name":"Write","tool_input":{{"file_path":"/work/big.txt","content":{content:?}}},"tool_response":{{"type":"create","filePath":"/work/big.txt","content":{content:?}}},"tool_use_id":"toolu_1"}}"#
    );
    assert!(payload.len() > 16 * 1024 * 1024);
    let received = reading_listener(&socket);
    let (output, elapsed) = run(
        delivering(helper(&["hook", "PostToolUse"], &dir.0, Some(&socket))),
        payload.as_bytes(),
    );
    assert_silent_success(&output);
    println!("{} MiB payload: {elapsed:?}", payload.len() / 1024 / 1024);

    let bytes = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(bytes.len() < 4096, "{} bytes", bytes.len());
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
    assert_eq!(single_event(&bytes).body.kind(), "tool.finished");
}

#[test]
fn background_jobs_are_labelled() {
    let dir = TempDir::new();
    let socket = dir.socket();
    for (job_dir, expected) in [
        (Some("/tmp/job-1"), ReportingTool::ClaudeCodeBackgroundJob),
        (Some(""), ReportingTool::ClaudeCode),
        (None, ReportingTool::ClaudeCode),
    ] {
        let received = reading_listener(&socket);
        let mut command = delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket)));
        if let Some(job_dir) = job_dir {
            command.env("CLAUDE_JOB_DIR", job_dir);
        }
        let (output, _) = run(command, PAYLOAD.as_bytes());
        assert_silent_success(&output);
        let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(event.tool, expected, "{job_dir:?}");
        std::fs::remove_file(&socket).unwrap();
    }
}

#[test]
fn the_project_folder_is_read_from_claude_project_dir() {
    let dir = TempDir::new();
    let socket = dir.socket();
    for (project_dir, expected) in [
        (Some("/work/project"), Some("/work/project")),
        (Some(""), None),
        (None, None),
    ] {
        let received = reading_listener(&socket);
        let mut command = delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket)));
        if let Some(project_dir) = project_dir {
            command.env("CLAUDE_PROJECT_DIR", project_dir);
        }
        let (output, _) = run(command, PAYLOAD.as_bytes());
        assert_silent_success(&output);
        let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(event.project_dir.as_deref(), expected, "{project_dir:?}");
        // The payload's `cwd` is still forwarded as it is.
        assert_eq!(event.cwd.as_deref(), Some("/work"));
        std::fs::remove_file(&socket).unwrap();
    }
}

#[test]
fn the_host_session_is_read_from_the_environment() {
    const ID: &str = "local_00000000-0000-4000-8000-000000000001";
    let dir = TempDir::new();
    let socket = dir.socket();
    let long_title = "a".repeat(nakama_schema::limits::HOST_TITLE_CHARS + 10);
    for (id, title, expected_id, expected_title) in [
        (
            Some(ID),
            Some("Fix login bug"),
            Some(ID),
            Some("Fix login bug".to_owned()),
        ),
        (
            Some(ID),
            Some("  Fix login bug \n"),
            Some(ID),
            Some("Fix login bug".to_owned()),
        ),
        (Some(""), Some(""), None, None),
        (Some(" "), Some(" \t"), None, None),
        (None, None, None, None),
        (
            Some(ID),
            Some(long_title.as_str()),
            Some(ID),
            Some(format!(
                "{}…",
                "a".repeat(nakama_schema::limits::HOST_TITLE_CHARS - 1)
            )),
        ),
    ] {
        let received = reading_listener(&socket);
        let mut command = delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket)));
        if let Some(id) = id {
            command.env("CLAUDE_CODE_HOST_SESSION_ID", id);
        }
        if let Some(title) = title {
            command.env("CLAUDE_CODE_SESSION_NAME", title);
        }
        let (output, _) = run(command, PAYLOAD.as_bytes());
        assert_silent_success(&output);
        let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(event.host_session_id.as_deref(), expected_id, "{id:?}");
        assert_eq!(event.host_title, expected_title, "{title:?}");
        std::fs::remove_file(&socket).unwrap();
    }
}

/// Writes the guard script Nakama installs (INS-2) into `dir`, pointing at `helper`.
fn installed_guard(dir: &Path, helper: &Path) -> PathBuf {
    let guard = dir.join("nakama-hook");
    std::fs::write(&guard, nakama_core::installer::guard_script(helper)).unwrap();
    std::fs::set_permissions(
        &guard,
        std::fs::Permissions::from_mode(nakama_core::installer::guard::GUARD_MODE),
    )
    .unwrap();
    guard
}

/// `sh -c '<guard>' <hook>`, as Claude Code runs a shell-form hook entry, with a clean environment.
fn through_guard(guard: &Path, hook: &str, home: &Path, socket: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(format!("'{}' {hook}", guard.display()))
        .env_clear()
        .env("HOME", home)
        .env("NAKAMA_SOCKET", socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[test]
fn installed_guard_with_no_socket_exits_0_silently() {
    // PRD 05 AC-5 with the real helper: the app is not running, so there is no socket.
    let dir = TempDir::new();
    let guard = installed_guard(&dir.0, Path::new(BINARY));
    let socket = dir.socket();
    for hook in ["SessionStart", "Stop", "Notification"] {
        let (output, _) = run(
            through_guard(&guard, hook, &dir.0, &socket),
            PAYLOAD.as_bytes(),
        );
        assert_silent_success(&output);
    }
    let (output, _) = run(
        through_guard(&guard, "PermissionRequest", &dir.0, &socket),
        PAYLOAD.as_bytes(),
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{}");
    assert!(output.stderr.is_empty());
    assert!(!socket.exists());
}

#[test]
fn installed_guard_with_the_app_deleted_exits_0_silently() {
    let dir = TempDir::new();
    let guard = installed_guard(&dir.0, &dir.0.join("Nakama.app/Contents/MacOS/nakama"));
    let (output, _) = run(
        through_guard(&guard, "Stop", &dir.0, &dir.socket()),
        PAYLOAD.as_bytes(),
    );
    assert_silent_success(&output);
}

#[test]
fn installed_guard_keeps_the_agent_as_the_helpers_parent() {
    // PRD 04 AC-5 with the guard Nakama writes, in both hook forms (spec question Q35).
    for exec_form in [false, true] {
        let dir = TempDir::new();
        let socket = dir.socket();
        let guard = installed_guard(&dir.0, Path::new(BINARY));
        let received = reading_listener(&socket);
        let mut command = through_guard(&guard, "Stop", &dir.0, &socket);
        if exec_form {
            command = Command::new(&guard);
            command
                .arg("Stop")
                .env_clear()
                .env("HOME", &dir.0)
                .env("NAKAMA_SOCKET", &socket)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
        let (output, _) = run(delivering(command), PAYLOAD.as_bytes());
        assert_silent_success(&output);
        let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(
            event.pid,
            Some(std::process::id()),
            "exec form: {exec_form}"
        );
    }
}

/// Runs the helper for `Stop` with `env` set on top of [`helper`]'s, through `adjust`; returns the
/// event it sent.
fn event_with(env: &[(&str, &str)], adjust: impl FnOnce(Command) -> Command) -> SessionEvent {
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let mut command = adjust(delivering(helper(&["hook", "Stop"], &dir.0, Some(&socket))));
    command.envs(env.iter().copied());
    let (output, _) = run(command, PAYLOAD.as_bytes());
    assert_silent_success(&output);
    single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap())
}

/// A PID that is not this test process: the Claude Code session a process inherited from.
const OUTER_PID: &str = "1";

#[test]
fn known_importers_are_labelled_by_name() {
    for (marker, value, name) in [
        ("GROK_HOOK_EVENT", "Stop", "Grok"),
        ("DEVIN_PROJECT_DIR", "/work/devin", "Devin"),
        ("CURSOR_PROJECT_DIR", "/work/cursor", "Cursor"),
    ] {
        let event = event_with(
            &[
                (marker, value),
                ("CLAUDE_CODE_MESSAGING_SOCKET", "/tmp/cc-socks/1.sock"),
            ],
            not_claude_code,
        );
        assert_eq!(
            event.tool,
            ReportingTool::OtherAgent {
                name: name.to_owned()
            },
            "{marker}"
        );
        assert_eq!(event.inbox_socket, None, "{marker}");
    }
}

#[test]
fn an_unknown_importer_is_labelled_by_its_process_name() {
    // The helper's parent is this test binary, which sets none of Claude Code's variables.
    let event = event_with(&[], not_claude_code);
    let ReportingTool::Unknown {
        process_name: Some(name),
    } = &event.tool
    else {
        panic!("{:?}", event.tool);
    };
    let binary = std::env::current_exe().unwrap();
    let binary = binary.file_name().unwrap().to_str().unwrap();
    assert!(
        !name.is_empty() && binary.starts_with(name.as_str()),
        "{name} / {binary}"
    );
}

#[test]
fn a_process_started_from_a_session_forwards_none_of_its_inherited_environment() {
    let outer_socket = format!("/tmp/cc-socks/{OUTER_PID}.sock");
    let inherited = [
        ("CLAUDE_PID", OUTER_PID),
        ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop"),
        ("CLAUDE_CODE_SESSION_ID", "outer-session"),
        (
            "CLAUDE_CODE_HOST_SESSION_ID",
            "local_00000000-0000-4000-8000-000000000001",
        ),
        ("CLAUDE_PROJECT_DIR", "/work/outer"),
        ("CLAUDE_CODE_MESSAGING_SOCKET", outer_socket.as_str()),
    ];
    let event = event_with(&inherited, |command| command);
    assert!(
        matches!(event.tool, ReportingTool::Unknown { .. }),
        "{:?}",
        event.tool
    );
    assert_eq!(event.inbox_socket, None);
    assert_eq!(event.host_session_id, None);
    assert_eq!(event.project_dir, None);
    assert_eq!(
        event.parent_session.map(|parent| parent.id).as_deref(),
        Some("outer-session")
    );
}

#[test]
fn an_inherited_socket_path_is_dropped() {
    // A Claude Code session of its own (its `CLAUDE_PID` is the helper's parent) that kept another
    // session's inbox socket.
    let event = event_with(
        &[("CLAUDE_CODE_MESSAGING_SOCKET", "/tmp/cc-socks/1.sock")],
        |command| command,
    );
    assert_eq!(event.tool, ReportingTool::ClaudeCode);
    assert_eq!(event.inbox_socket, None);
}

#[test]
fn a_scrubbed_environment_still_forwards() {
    // An environment scrub removed everything the helper reads but the entry point.
    let event = event_with(
        &[
            ("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1"),
            ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ],
        not_claude_code,
    );
    assert_eq!(event.tool, ReportingTool::ClaudeCode);
    assert_eq!(event.session.id, "session-1");
    assert_eq!(event.inbox_socket, None);
    assert_eq!(event.project_dir, None);
}

#[test]
fn a_hook_command_that_does_not_exec_still_reports_the_session() {
    // `sh -c '…; :'` keeps the shell as the helper's parent. The session id names this session, so
    // the run is still Claude Code's own, and its agent is `CLAUDE_PID` (this test process).
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let mut command = delivering(in_shell(r#""$0" hook Stop; :"#, &dir.0, &socket));
    command.envs([
        ("CLAUDE_CODE_SESSION_ID", "session-1"),
        ("CLAUDE_PROJECT_DIR", "/work/project"),
        (
            "CLAUDE_CODE_HOST_SESSION_ID",
            "local_00000000-0000-4000-8000-000000000001",
        ),
        ("CLAUDE_CODE_MESSAGING_SOCKET", own_inbox_socket().as_str()),
    ]);
    let (output, _) = run(command, PAYLOAD.as_bytes());
    assert_silent_success(&output);
    let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(event.tool, ReportingTool::ClaudeCode);
    assert_eq!(event.pid, Some(std::process::id()));
    assert_eq!(event.project_dir.as_deref(), Some("/work/project"));
    assert!(event.host_session_id.is_some());
    assert_eq!(event.inbox_socket, Some(own_inbox_socket()));
}

#[test]
fn an_orphaned_helper_still_reports_its_agent() {
    // The shell that starts the helper exits first, so `launchd` adopts the helper before it reads
    // its parent. `CLAUDE_PID` still names the agent (this test process).
    let dir = TempDir::new();
    let socket = dir.socket();
    let payload = dir.0.join("payload.json");
    std::fs::write(&payload, PAYLOAD).unwrap();
    let received = reading_listener(&socket);
    let mut command = delivering(in_shell(
        r#"(sleep 0.3; exec "$0" hook Stop < "$1") & exit 0"#,
        &dir.0,
        &socket,
    ));
    command
        .arg(&payload)
        .env("CLAUDE_PROJECT_DIR", "/work/project");
    let (output, _) = run(command, b"");
    assert_silent_success(&output);
    let event = single_event(&received.recv_timeout(Duration::from_secs(10)).unwrap());
    assert_eq!(event.tool, ReportingTool::ClaudeCode);
    assert_eq!(event.pid, Some(std::process::id()));
    assert_eq!(event.project_dir.as_deref(), Some("/work/project"));
}

#[test]
fn an_orphaned_tool_started_from_a_session_never_gets_its_inbox() {
    // A tool started from a session's shell (its `CLAUDE_PID`, session id and socket are that
    // session's: this test process's) whose helper `launchd` adopts: it never takes that session's
    // agent, nor its inbox socket.
    let dir = TempDir::new();
    let socket = dir.socket();
    let payload = dir.0.join("payload.json");
    std::fs::write(&payload, PAYLOAD).unwrap();
    let received = reading_listener(&socket);
    let mut command = delivering(in_shell(
        r#"(sleep 0.3; exec "$0" hook Stop < "$1") & exit 0"#,
        &dir.0,
        &socket,
    ));
    command.arg(&payload).envs([
        ("CLAUDE_CODE_SESSION_ID", "outer-session"),
        ("CLAUDE_PROJECT_DIR", "/work/outer"),
        (
            "CLAUDE_CODE_HOST_SESSION_ID",
            "local_00000000-0000-4000-8000-000000000001",
        ),
        ("CLAUDE_CODE_MESSAGING_SOCKET", own_inbox_socket().as_str()),
    ]);
    let (output, _) = run(command, b"");
    assert_silent_success(&output);
    let event = single_event(&received.recv_timeout(Duration::from_secs(10)).unwrap());
    // Its parent is root-owned `launchd`, which only the short process info names.
    assert_eq!(
        event.tool,
        ReportingTool::Unknown {
            process_name: Some("launchd".into())
        }
    );
    assert_eq!(event.inbox_socket, None);
    assert_eq!(event.host_session_id, None);
    assert_eq!(event.project_dir, None);
    assert_eq!(event.pid, Some(1));
}

#[test]
fn a_hook_is_stamped_when_it_starts_not_when_its_payload_arrives() {
    // An async hook's stdin can take seconds. The backend orders `PreToolUse` and the waited-for
    // `PermissionRequest` by their stamps, so a late payload must not move its stamp, or a
    // `wrap_up` question could be stamped after the turn's `Stop`.
    let dir = TempDir::new();
    let socket = dir.socket();
    let received = reading_listener(&socket);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-code");
    let payload = std::fs::read(fixtures.join("PreToolUse-Bash.json")).unwrap();
    // A first run of a new binary is slow to start on macOS.
    warm_up();
    let _guard = one_helper_at_a_time();
    let mut child = delivering(helper(&["hook", "PreToolUse"], &dir.0, Some(&socket)))
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let written = nakama_schema::Timestamp::now();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(&payload).unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    assert_silent_success(&output);
    let event = single_event(&received.recv_timeout(Duration::from_secs(5)).unwrap());
    let late = written.as_micros() - event.timestamp.as_micros().min(written.as_micros());
    assert!(
        late >= 300_000,
        "stamped {late} µs before the payload arrived; want about 400 ms"
    );
}
