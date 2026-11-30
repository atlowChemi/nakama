//! The probe scripts in `docs/probes/scripts/` (HKH-P1, HKH-P2, ING-P1), run against temporary
//! folders. Each run points `TMPDIR` at a temporary directory, so none touches the user's capture
//! folder.

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");

fn scripts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/probes/scripts")
}

/// A temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "nks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// A private capture folder in it.
    fn capture_dir(&self) -> PathBuf {
        let dir = self.0.join("nakama-probe");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Kills the child on drop, so a failed assertion leaves no process behind.
struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn now_us() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros(),
    )
    .unwrap()
}

/// The lines of `file` as JSON, once `found` holds for one of them (within 10 seconds).
fn wait_for_line(file: &Path, found: impl Fn(&Value) -> bool) -> Vec<Value> {
    let started = Instant::now();
    loop {
        let lines: Vec<Value> = std::fs::File::open(file)
            .map(|f| {
                BufReader::new(f)
                    .lines()
                    .map_while(Result::ok)
                    .filter_map(|line| serde_json::from_str(&line).ok())
                    .collect()
            })
            .unwrap_or_default();
        if lines.iter().any(&found) {
            return lines;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out: {lines:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_liveness_watcher_logs_when_a_process_exits_and_no_status() {
    let dir = TempDir::new();
    let capture = dir.capture_dir();
    let _watcher = Killed(
        Command::new("python3")
            .arg(scripts().join("probe-liveness-watch.py"))
            .arg(&capture)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    // A process that is not the watcher's child, killed by a signal: its real status is SIGKILL,
    // which kqueue cannot report to the watcher.
    let mut sleeper = Killed(Command::new("/bin/sleep").arg("30").spawn().unwrap());
    let pid = sleeper.0.id();
    let record = json!({
        "format": 2, "complete": true, "hook": "Stop", "started_at_us": now_us(),
        "ppid": pid, "ancestors": [{"pid": pid, "ppid": 1, "started": "", "exe": "/bin/sleep"}],
        "env_values": {},
    });
    std::fs::write(capture.join("1-1-Stop.json"), record.to_string()).unwrap();

    let log = capture.join("liveness.jsonl");
    wait_for_line(&log, |line| line["event"] == "watch" && line["pid"] == pid);
    sleeper.0.kill().unwrap();
    sleeper.0.wait().unwrap();
    let lines = wait_for_line(&log, |line| line["event"] == "exit" && line["pid"] == pid);
    let exit = lines
        .iter()
        .find(|line| line["event"] == "exit" && line["pid"] == pid)
        .unwrap();
    assert_eq!(exit["exe"], "sleep");
    assert!(exit["at_us"].is_u64());
    for field in ["exit_code", "signal", "wait_status"] {
        assert!(exit.get(field).is_none(), "{field} in {exit}");
    }
    let mode = std::fs::metadata(&log).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_summary_reads_the_version_from_the_exec_path_and_prints_no_payload() {
    let dir = TempDir::new();
    let capture = dir.capture_dir();
    let payload = r#"{"session_id":"private-session-id","hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"private command text"}}"#;
    for (name, execpath, entrypoint) in [
        (
            "1-1-PreToolUse",
            "/Users/someone/.local/share/claude/versions/2.1.322",
            "cli",
        ),
        (
            "2-2-PreToolUse",
            "/Users/someone/Library/Application Support/Claude/claude-code/2.1.331/abc/claude.app/Contents/MacOS/claude",
            "claude-desktop",
        ),
    ] {
        std::fs::write(capture.join(format!("{name}.stdin")), payload).unwrap();
        let record = json!({
            "format": 2, "complete": true, "hook": "PreToolUse", "started_at_us": 1,
            "stdin_read_at_us": 2, "finished_at_us": 3, "stdin_bytes": payload.len(),
            "stdin_file": format!("{name}.stdin"), "pid": 9, "ppid": 8,
            "ancestors": [{"pid": 8, "ppid": 1, "started": "", "exe": "claude"}],
            "env_names": ["CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_EXECPATH"],
            "env_values": {"CLAUDE_CODE_ENTRYPOINT": entrypoint, "CLAUDE_CODE_EXECPATH": execpath},
        });
        std::fs::write(capture.join(format!("{name}.json")), record.to_string()).unwrap();
    }
    let output = Command::new("python3")
        .arg(scripts().join("probe-summary.py"))
        .arg(&capture)
        .arg("--timeline")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("- cli: 2.1.322 (1)"), "{text}");
    assert!(text.contains("- claude-desktop: 2.1.331 (1)"), "{text}");
    assert!(text.contains("tool_input.command 2/2"), "{text}");
    for private in ["private command text", "private-session-id", "someone"] {
        assert!(!text.contains(private), "{private} printed: {text}");
    }
}

/// `probe-capture.sh` with `TMPDIR` and `HOME` in `dir`.
fn capture_script(dir: &TempDir, args: &[&str]) -> Output {
    Command::new("/bin/sh")
        .arg(scripts().join("probe-capture.sh"))
        .args(args)
        .env("TMPDIR", &dir.0)
        .env("HOME", &dir.0)
        .output()
        .unwrap()
}

#[test]
fn the_self_test_checks_the_helper_the_guard_runs() {
    let dir = TempDir::new();
    let capture = |args: &[&str]| {
        let out = capture_script(&dir, args);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code(), text)
    };
    let (_, text) = capture(&["on", "--no-watch"]);
    assert!(text.contains("Nakama is not connected"), "{text}");
    let (code, _) = capture(&["status"]);
    assert_eq!(code, Some(1), "no guard, nothing captured");

    // The guard Nakama writes, pointing at the debug helper through a path that needs quoting.
    let odd = dir.0.join("it's a dir");
    std::fs::create_dir(&odd).unwrap();
    std::os::unix::fs::symlink(BINARY, odd.join("nakama")).unwrap();
    let bin = dir.0.join(".nakama/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("nakama-hook"),
        nakama_core::installer::guard_script(&odd.join("nakama")),
    )
    .unwrap();
    let (code, text) = capture(&["status"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!("the hooks run {}", odd.join("nakama").display())),
        "{text}"
    );
    assert!(
        text.contains("captures (test record written and removed)"),
        "{text}"
    );

    // The guard pointing at a helper without the capture.
    std::fs::write(
        bin.join("nakama-hook"),
        nakama_core::installer::guard_script(Path::new("/usr/bin/true")),
    )
    .unwrap();
    let (code, text) = capture(&["status"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("wrote no record"), "{text}");
}

#[test]
fn the_capture_script_turns_capture_on_and_off_and_its_self_test_catches_a_helper_without_it() {
    let dir = TempDir::new();
    let out = capture_script(&dir, &["on", "--no-watch", "--helper", BINARY]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{out:?}");
    assert!(text.contains("capture is ON"), "{text}");
    assert!(
        text.contains("captures (test record written and removed)"),
        "{text}"
    );
    let capture = dir.0.join("nakama-probe");
    let mode = std::fs::metadata(&capture).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let left: Vec<_> = std::fs::read_dir(&capture).unwrap().collect();
    assert!(left.is_empty(), "the self-test cleans up: {left:?}");

    let out = capture_script(&dir, &["status", "--helper", BINARY]);
    assert!(out.status.success(), "{out:?}");

    // A helper that captures nothing, like a release build or one rebuilt without the capture.
    let out = capture_script(&dir, &["status", "--helper", "/usr/bin/true"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("wrote no record"));

    let out = capture_script(&dir, &["off"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{out:?}");
    assert!(text.contains("capture is OFF"), "{text}");
    assert!(!capture.exists());
    let moved = std::fs::read_dir(&dir.0)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("nakama-probe-done-")
        });
    assert!(moved, "the captures are kept");
}

/// `elicit-mcp.py` (HKH-P1b) over its stdio, as an MCP client drives it.
struct ElicitServer {
    child: Killed,
    stdin: std::process::ChildStdin,
    lines: std::sync::mpsc::Receiver<Value>,
}

impl ElicitServer {
    fn start(wait_seconds: &str) -> Self {
        let mut child = Command::new("python3")
            .arg("-I")
            .arg(scripts().join("elicit-mcp.py"))
            .env("PROBE_ELICIT_WAIT_SECONDS", wait_seconds)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("python3 runs");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if sender.send(serde_json::from_str(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        Self {
            child: Killed(child),
            stdin,
            lines,
        }
    }

    fn send_raw(&mut self, text: &str) {
        use std::io::Write;
        writeln!(self.stdin, "{text}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn send(&mut self, message: &Value) {
        self.send_raw(&message.to_string());
    }

    fn recv(&self) -> Value {
        self.lines
            .recv_timeout(Duration::from_secs(10))
            .expect("a reply")
    }

    /// `initialize` with the elicitation capability, asking for `version`.
    fn initialize(&mut self, version: &str) -> Value {
        self.send(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": version, "capabilities": {"elicitation": {}},
            "clientInfo": {"name": "test", "version": "0"}}}),
        );
        let reply = self.recv();
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply
    }

    /// Calls the tool with request id `id` and returns the form request it sends.
    fn call(&mut self, id: u64) -> Value {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "ask_color", "arguments": {}}}));
        let form = self.recv();
        assert_eq!(form["method"], "elicitation/create");
        form
    }
}

fn tool_text(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn elicit_server_answers_accept_and_decline() {
    let mut server = ElicitServer::start("120");
    let init = server.initialize("2025-06-18");
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    server.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    assert_eq!(server.recv()["result"]["tools"][0]["name"], "ask_color");

    let form = server.call(3);
    // A ping while the form is open is still answered.
    server.send(&json!({"jsonrpc": "2.0", "id": 4, "method": "ping"}));
    assert_eq!(
        server.recv(),
        json!({"jsonrpc": "2.0", "id": 4, "result": {}})
    );
    server.send(&json!({"jsonrpc": "2.0", "id": form["id"],
        "result": {"action": "accept", "content": {"color": "green"}}}));
    let reply = server.recv();
    assert_eq!(reply["id"], 3);
    assert_eq!(
        tool_text(&reply),
        r#"action: accept, content: {"color": "green"}"#
    );

    let form = server.call(5);
    server.send(&json!({"jsonrpc": "2.0", "id": form["id"], "result": {"action": "decline"}}));
    assert_eq!(tool_text(&server.recv()), "action: decline, content: null");
    drop(server.child);
}

/// A cancelled call or a form left unanswered ends the wait, and the server takes requests again.
#[test]
fn elicit_server_never_stays_busy() {
    let mut server = ElicitServer::start("1");
    server.initialize("2025-06-18");

    server.call(2);
    server.send(
        &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": 2, "reason": "user pressed Esc"}}),
    );
    let reply = server.recv();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["result"]["isError"], true);

    server.call(3);
    let started = Instant::now();
    let reply = server.recv();
    assert_eq!(reply["id"], 3);
    assert!(tool_text(&reply).contains("within 1 s"), "{reply}");
    assert!(started.elapsed() < Duration::from_secs(5));

    server.send(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"}));
    assert_eq!(server.recv()["id"], 4);
}

/// The server pins the protocol version it implements, and skips what is not a JSON object.
#[test]
fn elicit_server_pins_its_version_and_skips_junk() {
    let mut server = ElicitServer::start("120");
    server.send_raw("[1, 2]");
    server.send_raw("not json");
    server.send_raw("42");
    let init = server.initialize("2099-01-01");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
}
