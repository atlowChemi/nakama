//! The debug-only probe capture (`src/probe.rs`), end to end with the built debug binary.
//!
//! Every run clears the environment and points `HOME`, `TMPDIR` and `NAKAMA_SOCKET` at a temporary
//! directory, so no test touches the user's real `~/.nakama`, `~/.claude` or capture folder.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::framing::BatchReader;
use nakama_schema::{Message, SessionEvent};
use serde_json::Value;

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const PAYLOAD: &str = r#"{"session_id":"session-1","cwd":"/work","hook_event_name":"Stop","extra":{"keep":"as given"}}"#;
const OAUTH_TOKEN: &str = "oauth-token-value-never-captured";
const MESSAGING_TOKEN: &str = "messaging-token-value-never-captured";
const OTHER_SECRET: &str = "other-value-never-captured";

/// A temporary directory with `home/` and `tmp/` in it, removed on drop. Kept short: Unix socket
/// paths are limited to 104 bytes.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "nkp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(path.join("home")).unwrap();
        std::fs::create_dir_all(path.join("tmp")).unwrap();
        Self(path)
    }

    fn tmp(&self) -> PathBuf {
        self.0.join("tmp")
    }

    fn socket(&self) -> PathBuf {
        self.0.join("n.sock")
    }

    /// Creates the capture folder with `mode`.
    fn capture_dir(&self, mode: u32) -> PathBuf {
        let dir = self.tmp().join("nakama-probe");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
        dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let capture = self.tmp().join("nakama-probe");
        // A read-only folder must be writable again to be removed.
        let _ = std::fs::set_permissions(&capture, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `nakama hook <hook>` with a clean environment, the temporary `HOME` and `TMPDIR`, a socket, a
/// generous time budget unless `deadline_ms` is given, and Claude-like variables including tokens.
fn helper(dir: &TempDir, hook: &str, deadline_ms: &str) -> Command {
    let mut command = Command::new(BINARY);
    command
        .args(["hook", hook])
        .env_clear()
        .env("HOME", dir.0.join("home"))
        .env("TMPDIR", dir.tmp())
        .env("NAKAMA_SOCKET", dir.socket())
        .env("NAKAMA_HOOK_DEADLINE_MS", deadline_ms)
        .env("CLAUDE_CODE_OAUTH_TOKEN", OAUTH_TOKEN)
        .env("CLAUDE_CODE_MESSAGING_TOKEN", MESSAGING_TOKEN)
        .env("CLAUDE_CODE_SOMETHING_NEW", OTHER_SECRET)
        .env("CLAUDE_CODE_ENTRYPOINT", "claude-desktop")
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_host-id")
        .env("CLAUDE_PROJECT_DIR", "/project")
        .env("ANTHROPIC_API_KEY", OTHER_SECRET)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Runs `command` with `stdin` written and closed.
fn run(mut command: Command, stdin: &[u8]) -> Output {
    let mut child = command.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let _ = pipe.write_all(stdin);
    drop(pipe);
    child.wait_with_output().unwrap()
}

/// A listener that accepts one connection and sends back everything it read.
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

/// Runs one hook with a listener on the socket; returns the output and the event it delivered,
/// with its random id and timestamp cleared so two runs compare equal.
fn deliver(dir: &TempDir, hook: &str) -> (Output, SessionEvent) {
    let socket = dir.socket();
    let _ = std::fs::remove_file(&socket);
    let received = reading_listener(&socket);
    let output = run(helper(dir, hook, "30000"), PAYLOAD.as_bytes());
    let bytes = received.recv_timeout(Duration::from_secs(10)).unwrap();
    let batches: Vec<_> = BatchReader::new(bytes.as_slice())
        .collect::<Result<_, _>>()
        .unwrap();
    let [batch] = batches.as_slice() else {
        panic!("expected one batch: {batches:?}");
    };
    let [Message::SessionEvent(event)] = batch.messages.as_slice() else {
        panic!("expected one event: {batch:?}");
    };
    let mut event = event.clone();
    event.id.clear();
    event.timestamp = nakama_schema::Timestamp::from_micros(0);
    (output, event)
}

fn assert_exit_0(output: &Output, stdout: &[u8]) {
    assert_eq!(output.status.code(), Some(0), "{:?}", output.status);
    assert_eq!(output.stdout, stdout);
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
}

/// Every entry in `dir`, sorted.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    entries
}

#[test]
fn nothing_is_written_when_the_folder_is_absent() {
    let dir = TempDir::new();
    let (output, _) = deliver(&dir, "Stop");
    assert_exit_0(&output, b"");
    assert!(entries(&dir.tmp()).is_empty(), "{:?}", entries(&dir.tmp()));
}

#[test]
fn nothing_is_written_to_a_folder_others_can_read() {
    let dir = TempDir::new();
    let capture = dir.capture_dir(0o755);
    let (output, _) = deliver(&dir, "Stop");
    assert_exit_0(&output, b"");
    assert!(entries(&capture).is_empty());
}

/// The capture records in `dir` (`.json`), sorted.
fn records(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect()
}

/// The one record in `dir`, parsed, and its `.stdin` file's path.
fn single_record(dir: &Path) -> (Value, PathBuf) {
    let files = records(dir);
    let [file] = files.as_slice() else {
        panic!("expected one record: {:?}", entries(dir));
    };
    let record: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let stdin = dir.join(record["stdin_file"].as_str().unwrap());
    (record, stdin)
}

#[test]
fn a_capture_holds_the_run_and_only_allowlisted_values() {
    let dir = TempDir::new();
    let capture = dir.capture_dir(0o700);
    // `PermissionRequest` sends nothing yet (HKH-3 maps it), but prints its `{}` and is captured.
    let output = run(
        helper(&dir, "PermissionRequest", "30000"),
        PAYLOAD.as_bytes(),
    );
    assert_exit_0(&output, b"{}");

    let files = entries(&capture);
    let names: Vec<_> = files
        .iter()
        .map(|file| file.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    let [json, stdin] = names.as_slice() else {
        panic!("expected a record and its payload: {names:?}");
    };
    assert!(json.ends_with("-PermissionRequest.json"), "{json}");
    assert!(stdin.ends_with("-PermissionRequest.stdin"), "{stdin}");
    for file in &files {
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        let text = String::from_utf8(std::fs::read(file).unwrap()).unwrap();
        for secret in [OAUTH_TOKEN, MESSAGING_TOKEN, OTHER_SECRET] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
    }

    let (record, stdin) = single_record(&capture);
    assert_eq!(record["format"], 2);
    assert_eq!(record["complete"], true);
    assert_eq!(record["hook"], "PermissionRequest");
    // The payload byte for byte, fields outside the helper's allowlist included.
    assert_eq!(std::fs::read(stdin).unwrap(), PAYLOAD.as_bytes());
    assert_eq!(record["stdin_bytes"], PAYLOAD.len());
    assert_eq!(record["ppid"], std::process::id());
    assert_eq!(record["ancestors"][0]["pid"], std::process::id());
    assert!(
        record["ancestors"][0]["exe"]
            .as_str()
            .is_some_and(|exe| !exe.is_empty())
    );
    let started = record["started_at_us"].as_u64().unwrap();
    let read = record["stdin_read_at_us"].as_u64().unwrap();
    let finished = record["finished_at_us"].as_u64().unwrap();
    assert!(started <= read && read <= finished, "{record}");
    assert_eq!(
        record["env_names"],
        serde_json::json!([
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_HOST_SESSION_ID",
            "CLAUDE_CODE_MESSAGING_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_SOMETHING_NEW",
            "CLAUDE_PROJECT_DIR",
        ])
    );
    assert_eq!(
        record["env_values"],
        serde_json::json!({
            "CLAUDE_CODE_ENTRYPOINT": "claude-desktop",
            "CLAUDE_CODE_HOST_SESSION_ID": "local_host-id",
            "CLAUDE_PROJECT_DIR": "/project",
        })
    );
}

#[test]
fn the_process_chain_is_read_in_any_locale() {
    // `ps -o lstart` follows the locale; in Hebrew or Japanese the start time is not five words.
    for locale in ["he_IL.UTF-8", "ja_JP.UTF-8"] {
        let dir = TempDir::new();
        let capture = dir.capture_dir(0o700);
        let mut command = helper(&dir, "Stop", "30000");
        command.env("LANG", locale).env("LC_TIME", locale);
        assert_exit_0(&run(command, PAYLOAD.as_bytes()), b"");
        let (record, _) = single_record(&capture);
        let ancestors = record["ancestors"].as_array().unwrap();
        assert!(!ancestors.is_empty(), "{locale}: {record}");
        assert_eq!(ancestors[0]["pid"], std::process::id(), "{locale}");
    }
}

#[test]
fn a_large_payload_is_captured_whole_within_the_real_budgets() {
    // A `Write` of a large file carries the whole file in `PreToolUse` and `PermissionRequest`.
    let dir = TempDir::new();
    let capture = dir.capture_dir(0o700);
    let payload = format!(
        r#"{{"session_id":"session-1","tool_name":"Write","tool_input":{{"content":"{}"}}}}"#,
        "x".repeat(8 * 1024 * 1024)
    );
    let mut command = helper(&dir, "PreToolUse", "0");
    // The real budgets: no stretching.
    command.env_remove("NAKAMA_HOOK_DEADLINE_MS");
    assert_exit_0(&run(command, payload.as_bytes()), b"");
    let (record, stdin) = single_record(&capture);
    assert_eq!(record["stdin_bytes"], payload.len());
    assert_eq!(std::fs::read(stdin).unwrap(), payload.as_bytes());
    println!("8 MiB payload: complete {}", record["complete"]);
}

#[test]
fn a_killed_run_leaves_its_first_record() {
    // A socket bound but never accepted, and an event far larger than its buffers, block the send
    // for the stretched write budget; the helper is killed meanwhile, before its full record.
    let dir = TempDir::new();
    let capture = dir.capture_dir(0o700);
    let _listener = UnixListener::bind(dir.socket()).unwrap();
    let payload = format!(
        r#"{{"session_id":"session-1","cwd":"{}"}}"#,
        "x".repeat(1024 * 1024)
    );
    let mut command = helper(&dir, "Stop", "30000");
    let mut child = command.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(payload.as_bytes()).unwrap();
    drop(pipe);
    let waited = Instant::now();
    // The first record is written before the payload: wait for both.
    while entries(&capture)
        .iter()
        .filter(|path| !path.file_name().unwrap().to_string_lossy().starts_with('.'))
        .count()
        < 2
        && waited.elapsed() < Duration::from_secs(10)
    {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "the send should still block"
    );
    child.kill().unwrap();
    child.wait().unwrap();

    let (record, stdin) = single_record(&capture);
    assert_eq!(record["complete"], false, "{record}");
    assert_eq!(record["hook"], "Stop");
    assert_eq!(record["stdin_bytes"], payload.len());
    assert!(record["finished_at_us"].is_null());
    assert_eq!(std::fs::read(stdin).unwrap(), payload.as_bytes());
}

#[test]
fn capture_never_changes_delivery_or_exit() {
    // The same run with no folder, a working folder and a read-only folder (the write fails):
    // the same event, the same exit code, the same stdout.
    for hook in ["Stop", "SessionStart"] {
        let off = TempDir::new();
        let (output, without) = deliver(&off, hook);
        assert_exit_0(&output, b"");

        let on = TempDir::new();
        let capture = on.capture_dir(0o700);
        let (output, with) = deliver(&on, hook);
        assert_exit_0(&output, b"");
        assert_eq!(with, without, "{hook}: capturing");
        assert_eq!(entries(&capture).len(), 2, "{hook}: record and payload");

        let read_only = TempDir::new();
        let capture = read_only.capture_dir(0o500);
        let (output, failed) = deliver(&read_only, hook);
        assert_exit_0(&output, b"");
        assert_eq!(failed, without, "{hook}: read-only folder");
        std::fs::set_permissions(&capture, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(entries(&capture).is_empty(), "{hook}");
    }
    // `PermissionRequest`'s answer is `{}` in every case.
    for mode in [None, Some(0o700), Some(0o500)] {
        let dir = TempDir::new();
        if let Some(mode) = mode {
            dir.capture_dir(mode);
        }
        let output = run(
            helper(&dir, "PermissionRequest", "30000"),
            PAYLOAD.as_bytes(),
        );
        assert_exit_0(&output, b"{}");
    }
}

#[test]
fn a_late_run_skips_the_full_record() {
    // With every budget at 60 ms, less than the time a full record keeps in hand is left once the
    // hook is done: the full record is skipped (the first one may or may not have landed by the
    // time the process exits), and the run still exits 0 quietly.
    let dir = TempDir::new();
    let capture = dir.capture_dir(0o700);
    let output = run(helper(&dir, "Stop", "60"), PAYLOAD.as_bytes());
    assert_exit_0(&output, b"");
    for file in records(&capture) {
        let record: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(record["complete"], false, "{record}");
    }
}

#[test]
fn capture_code_is_debug_only() {
    // A release build must contain none of the capture. `main.rs` declares the module, and the
    // helper calls into it, only under `#[cfg(debug_assertions)]`: a call outside it would not
    // compile in release, where the module does not exist. This checks each mention is guarded, so
    // the guard cannot be dropped silently while release builds are rare.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut mentions = 0;
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for path in entries(&dir) {
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.file_name().is_some_and(|name| name == "probe.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lines: Vec<_> = text.lines().map(str::trim).collect();
            for (index, line) in lines.iter().enumerate() {
                if line.starts_with("//") || !(line.contains("probe::") || *line == "mod probe;") {
                    continue;
                }
                mentions += 1;
                assert!(
                    index > 0 && lines[index - 1] == "#[cfg(debug_assertions)]",
                    "{}:{}: `{line}` is not under #[cfg(debug_assertions)]",
                    path.display(),
                    index + 1
                );
            }
        }
    }
    assert_eq!(mentions, 4, "mod probe; start; record_stdin; finish");
}

#[test]
#[ignore = "builds the release helper (slow); CI runs it in its own step"]
fn release_binary_has_no_capture() {
    // The workspace's own target folder, so CI's cache keeps the release build between runs.
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "nakama-helper",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    let release = std::fs::read(target.join("release/nakama")).unwrap();
    let debug = std::fs::read(BINARY).unwrap();
    let contains = |binary: &[u8], needle: &str| {
        binary
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    // Strings only the capture uses ("nakama-probe" alone would also match a checkout's path):
    // record fields, a variable only its allowlist reads, and its `ps` format. Not
    // `CLAUDE_CODE_ENTRYPOINT`, which the release helper reads to tell Claude Code apart (HKH-5).
    for needle in [
        "stdin_read_at_us",
        "stdin_file",
        "CLAUDE_CODE_EXECPATH",
        "pid=,ppid=,lstart=,comm=",
    ] {
        assert!(
            contains(&debug, needle),
            "{needle} missing from the debug binary"
        );
        assert!(
            !contains(&release, needle),
            "{needle} found in the release binary"
        );
    }
}
