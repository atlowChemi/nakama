//! The permission hold (RPL-1) with the built `nakama` binary: PRD 09 AC-1 against a fake
//! backend, then end to end against the real ingest server and the app's permission decisions.
//!
//! Every run clears the environment and points `HOME` and `NAKAMA_SOCKET` at a temporary
//! directory, so no test touches the user's real `~/.nakama` or `~/.claude`. Runs that hold use a
//! short hold ([`HOLD_ENV`]) where nobody answers, and stretched step budgets, so a loaded machine
//! never drops the request the test waits on.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nakama_core::ingest::{IngestConfig, IngestServer};
use nakama_core::reducer::SessionState;
use nakama_core::replies::permission::{Choice, Decisions, PendingDecision};
use nakama_schema::framing::{decode_batch, encode_batch, encode_response};
use nakama_schema::{
    Batch, Decision, EventBody, Message, PermissionDecision, RejectReason, Rejection, RequestBody,
    Response, ResponseBody, SCHEMA_VERSION, SessionEvent, TurnFinished,
};

const BINARY: &str = env!("CARGO_BIN_EXE_nakama");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude-code");
const HOLD_ENV: &str = "NAKAMA_PERMISSION_HOLD_MS";

const ALLOW: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#;
const DENY: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"The user denied this tool call from Nakama."}}}"#;

/// Longer than any answer here takes, far shorter than a real hold.
const PROMPTLY: Duration = Duration::from_secs(10);

/// The hold of the end-to-end runs: past [`PROMPTLY`], so a run that ends by its hold rather than
/// by what the test did fails the test instead of hanging it for a day.
const TEST_HOLD: Duration = Duration::from_secs(30);

/// Held while a helper runs: helpers spawned concurrently can inherit each other's pipes on
/// macOS, so one held helper would keep another test's `wait_with_output` waiting.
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
            "nkp-{}-{}",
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

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

/// `nakama hook PermissionRequest` as Claude Code runs it (`CLAUDE_PID` is this process), with a
/// clean environment in `home`, sending to `socket`.
fn permission_hook(home: &Path, socket: &Path) -> Command {
    let mut command = Command::new(BINARY);
    command
        .args(["hook", "PermissionRequest"])
        .env_clear()
        .env("HOME", home)
        .env("NAKAMA_SOCKET", socket)
        .env("CLAUDE_PID", std::process::id().to_string())
        // The debug helper on a loaded machine can miss the real step budgets.
        .env("NAKAMA_HOOK_DEADLINE_MS", "30000")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Starts `command` with `payload` written to its stdin and closed.
fn spawn(mut command: Command, payload: &[u8]) -> Child {
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(payload);
    drop(stdin);
    child
}

/// Runs `command` to the end; its output and how long it ran.
fn run(command: Command, payload: &[u8]) -> (Output, Duration) {
    let _guard = one_helper_at_a_time();
    let started = Instant::now();
    let output = spawn(command, payload).wait_with_output().unwrap();
    (output, started.elapsed())
}

fn assert_printed(output: &Output, expected: &str) {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    assert!(output.stderr.is_empty(), "{output:?}");
}

/// What a fake app does with a request.
enum Backend {
    /// Writes this answer.
    Answer(ResponseBody),
    /// Writes this answer after a while.
    AnswerAfter(Duration, ResponseBody),
    /// Never answers, and keeps the connection open until the helper closes it.
    Silent,
    /// Closes the connection without answering.
    Close,
}

/// What the fake app saw: the batch, then the helper closing the connection.
enum Seen {
    Batch(Batch),
    Closed,
}

/// A fake app on `socket` that reads one batch, acts as `backend` says, and reports what it saw.
fn fake_app(socket: &Path, backend: Backend) -> mpsc::Receiver<Seen> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sender, seen) = mpsc::channel();
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut line = Vec::new();
        reader.read_until(b'\n', &mut line).unwrap();
        let batch = decode_batch(line.strip_suffix(b"\n").unwrap()).unwrap();
        let request = batch.request.clone();
        sender.send(Seen::Batch(batch)).unwrap();
        let backend = match backend {
            Backend::AnswerAfter(wait, body) => {
                thread::sleep(wait);
                Backend::Answer(body)
            }
            backend => backend,
        };
        match backend {
            Backend::Answer(body) => {
                let request = request.expect("a request");
                let response = Response::to(&request, body);
                (&stream)
                    .write_all(&encode_response(&response).unwrap())
                    .unwrap();
            }
            Backend::Silent | Backend::AnswerAfter(..) => {}
            Backend::Close => return,
        }
        // The helper must not send more before its answer; it only closes the connection.
        let mut rest = Vec::new();
        let _ = reader.read_to_end(&mut rest);
        assert!(rest.is_empty(), "sent more: {rest:?}");
        let _ = sender.send(Seen::Closed);
    });
    seen
}

fn batch(seen: &mpsc::Receiver<Seen>) -> Batch {
    match seen.recv_timeout(PROMPTLY).expect("no batch") {
        Seen::Batch(batch) => batch,
        Seen::Closed => panic!("closed before a batch"),
    }
}

fn decision(decision: Decision) -> ResponseBody {
    ResponseBody::PermissionDecision(PermissionDecision { decision })
}

/// The request names the attention event its batch carries, and holds for 30 s less than the
/// installed timeout, so the app's wait ends before Claude Code ends the hook (Q82).
fn assert_asks_about_its_attention(batch: &Batch) {
    let request = batch.request.as_ref().expect("a request");
    assert_eq!(request.schema_version, SCHEMA_VERSION);
    assert_eq!(
        request.timeout_ms,
        nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS * 1000 - 30_000
    );
    let RequestBody::PermissionDecision(body) = &request.body;
    let [Message::SessionEvent(event)] = batch.messages.as_slice() else {
        panic!("{:?}", batch.messages);
    };
    assert_eq!(body.event_id, event.id);
    assert!(matches!(event.body, EventBody::AttentionRequested(_)));
}

/// PRD 09 AC-1: an app that answers allow gets the allow output, at once, exit 0.
#[test]
fn an_allow_prints_the_allow_output() {
    let dir = TempDir::new();
    let seen = fake_app(&dir.socket(), Backend::Answer(decision(Decision::Allow)));
    let (output, elapsed) = run(
        permission_hook(&dir.0, &dir.socket()),
        &fixture("PermissionRequest-Bash.json"),
    );
    assert_printed(&output, ALLOW);
    assert!(elapsed < PROMPTLY, "took {elapsed:?}");
    assert_asks_about_its_attention(&batch(&seen));
    assert!(matches!(seen.recv_timeout(PROMPTLY), Ok(Seen::Closed)));
    // Nothing was written in the home: no settings, so no permission rule (FR-3).
    assert_eq!(
        std::fs::read_dir(&dir.0).unwrap().count(),
        1,
        "only the socket"
    );
}

/// With the real step budgets, the hold outlasts the helper's usual watchdog: an answer that
/// takes longer than every budget still reaches the session.
#[test]
fn the_hold_outlasts_the_usual_watchdog() {
    let dir = TempDir::new();
    let wait = Duration::from_millis(1_500);
    let _seen = fake_app(
        &dir.socket(),
        Backend::AnswerAfter(wait, decision(Decision::Allow)),
    );
    let mut command = permission_hook(&dir.0, &dir.socket());
    command.env_remove("NAKAMA_HOOK_DEADLINE_MS");
    let (output, elapsed) = run(command, &fixture("PermissionRequest-Bash.json"));
    assert_printed(&output, ALLOW);
    assert!(elapsed >= wait, "answered after {elapsed:?}");
}

#[test]
fn a_deny_prints_the_deny_output() {
    let dir = TempDir::new();
    let _seen = fake_app(&dir.socket(), Backend::Answer(decision(Decision::Deny)));
    let (output, _) = run(
        permission_hook(&dir.0, &dir.socket()),
        &fixture("PermissionRequest-Bash.json"),
    );
    assert_printed(&output, DENY);
}

/// A sub-agent's and an MCP tool's permissions are held too.
#[test]
fn every_permission_is_held() {
    for payload in [
        "PermissionRequest-subagent.json",
        "PermissionRequest-mcp.json",
    ] {
        let dir = TempDir::new();
        let seen = fake_app(&dir.socket(), Backend::Answer(decision(Decision::Allow)));
        let (output, _) = run(permission_hook(&dir.0, &dir.socket()), &fixture(payload));
        assert_printed(&output, ALLOW);
        assert_asks_about_its_attention(&batch(&seen));
    }
}

/// No decision from the app, in any form: the neutral answer.
#[test]
fn anything_but_allow_or_deny_prints_no_decision() {
    let answers = [
        decision(Decision::Undecided),
        ResponseBody::Rejected(Rejection {
            reason: RejectReason::Unsupported,
            message: "this app does not answer `permission_decision` requests".to_owned(),
        }),
    ];
    for body in answers {
        let dir = TempDir::new();
        let _seen = fake_app(&dir.socket(), Backend::Answer(body.clone()));
        let (output, elapsed) = run(
            permission_hook(&dir.0, &dir.socket()),
            &fixture("PermissionRequest-Bash.json"),
        );
        assert_printed(&output, "{}");
        assert!(elapsed < PROMPTLY, "{body:?}: took {elapsed:?}");
    }
    let dir = TempDir::new();
    let _seen = fake_app(&dir.socket(), Backend::Close);
    let (output, elapsed) = run(
        permission_hook(&dir.0, &dir.socket()),
        &fixture("PermissionRequest-Bash.json"),
    );
    assert_printed(&output, "{}");
    assert!(elapsed < PROMPTLY, "closed: took {elapsed:?}");
}

/// PRD 09 AC-1: with no answer, `{}` once the hold has passed (shortened here), and the
/// connection closes.
#[test]
fn no_answer_prints_no_decision_after_the_hold() {
    let dir = TempDir::new();
    let seen = fake_app(&dir.socket(), Backend::Silent);
    let hold = Duration::from_millis(1_500);
    let mut command = permission_hook(&dir.0, &dir.socket());
    command.env(HOLD_ENV, hold.as_millis().to_string());
    let (output, elapsed) = run(command, &fixture("PermissionRequest-Bash.json"));
    assert_printed(&output, "{}");
    assert!(elapsed >= hold, "gave up after {elapsed:?}");
    assert!(elapsed < hold + PROMPTLY, "took {elapsed:?}");
    let request = batch(&seen).request.unwrap();
    assert_eq!(u128::from(request.timeout_ms), hold.as_millis());
    assert!(matches!(seen.recv_timeout(PROMPTLY), Ok(Seen::Closed)));
}

/// PRD 09 AC-1 and decision 3: with no app running, `{}` and exit at once.
#[test]
fn no_app_prints_no_decision_at_once() {
    let dir = TempDir::new();
    let mut fastest = Duration::MAX;
    for _ in 0..3 {
        let mut command = permission_hook(&dir.0, &dir.socket());
        // The real budgets: a missing socket must not cost the session the stretched ones.
        command.env_remove("NAKAMA_HOOK_DEADLINE_MS");
        let (output, elapsed) = run(command, &fixture("PermissionRequest-Bash.json"));
        assert_printed(&output, "{}");
        fastest = fastest.min(elapsed);
    }
    assert!(fastest < Duration::from_millis(250), "took {fastest:?}");
    assert!(!dir.socket().exists());
}

/// Q84: an `AskUserQuestion` with one question taking one option is held, and an answer from
/// the app allows the call with the call's own input plus the answer, keyed by the question.
#[test]
fn an_answered_ask_user_question_allows_the_call_with_the_answer() {
    let dir = TempDir::new();
    let seen = fake_app(
        &dir.socket(),
        Backend::Answer(decision(Decision::Answer {
            option: "Option B".to_owned(),
        })),
    );
    let payload = fixture("PermissionRequest-AskUserQuestion.json");
    let (output, elapsed) = run(permission_hook(&dir.0, &dir.socket()), &payload);
    assert!(elapsed < PROMPTLY, "took {elapsed:?}");
    assert_asks_about_its_attention(&batch(&seen));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let sent: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    let mut input = sent["tool_input"].clone();
    input["answers"] = serde_json::json!({ "Question 1?": "Option B" });
    assert_eq!(
        printed,
        serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": { "behavior": "allow", "updatedInput": input }
            }
        })
    );
}

/// Probe Q-9: the answer is the call's own input, every field Claude Code sent kept as it was
/// (fields Nakama does not know too), plus `answers`.
#[test]
fn the_answer_keeps_every_field_of_the_calls_input() {
    let mut payload: serde_json::Value =
        serde_json::from_slice(&fixture("PermissionRequest-AskUserQuestion.json")).unwrap();
    payload["tool_input"]["metadata"] = serde_json::json!({ "source": "plan", "n": 1.5 });
    payload["tool_input"]["questions"][0]["preview"] = serde_json::json!(["a", { "b": null }]);
    let dir = TempDir::new();
    let _seen = fake_app(
        &dir.socket(),
        Backend::Answer(decision(Decision::Answer {
            option: "Option B".to_owned(),
        })),
    );
    let (output, _) = run(
        permission_hook(&dir.0, &dir.socket()),
        &serde_json::to_vec(&payload).unwrap(),
    );
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut input = payload["tool_input"].clone();
    input["answers"] = serde_json::json!({ "Question 1?": "Option B" });
    assert_eq!(
        printed["hookSpecificOutput"]["decision"]["updatedInput"],
        input
    );
}

/// Probe Q-9: an input the helper could not keep exactly as sent (here a lone surrogate, which
/// it must replace to read the payload) is never answered: the call is not held, `{}` at once,
/// and the session shows its own picker.
#[test]
fn a_question_whose_input_was_not_kept_exactly_is_never_held() {
    let payload = String::from_utf8(fixture("PermissionRequest-AskUserQuestion.json"))
        .unwrap()
        .replacen("Question 1?", "Question 1? \\ud83d", 1);
    assert!(payload.contains(r"\ud83d"));
    let dir = TempDir::new();
    let seen = fake_app(&dir.socket(), Backend::Silent);
    let (output, elapsed) = run(permission_hook(&dir.0, &dir.socket()), payload.as_bytes());
    assert_printed(&output, "{}");
    assert!(elapsed < PROMPTLY, "took {elapsed:?}");
    let batch = batch(&seen);
    assert_eq!(batch.request, None);
    assert_eq!(batch.messages.len(), 1);
}

/// Review: a question the lenient read would take for one pick, but whose input as sent the helper
/// could not answer (a second, unreadable question; a `multiSelect` that is not a bool), is
/// never held: `{}` at once, and the session's own picker answers it.
#[test]
fn a_question_it_could_not_answer_as_sent_is_never_held() {
    let base: serde_json::Value =
        serde_json::from_slice(&fixture("PermissionRequest-AskUserQuestion.json")).unwrap();
    let mut extra = base.clone();
    extra["tool_input"]["questions"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!(5));
    let mut text_flag = base;
    text_flag["tool_input"]["questions"][0]["multiSelect"] = serde_json::json!("true");
    for payload in [extra, text_flag] {
        let dir = TempDir::new();
        let seen = fake_app(&dir.socket(), Backend::Silent);
        let (output, elapsed) = run(
            permission_hook(&dir.0, &dir.socket()),
            &serde_json::to_vec(&payload).unwrap(),
        );
        assert_printed(&output, "{}");
        assert!(elapsed < PROMPTLY, "took {elapsed:?}");
        let batch = batch(&seen);
        assert_eq!(batch.request, None, "{payload}");
        assert_eq!(batch.messages.len(), 1);
    }
}

/// "Other": the user's own words answer the question as typed, though no option is labelled so.
#[test]
fn other_words_allow_the_call_with_them_as_the_answer() {
    let dir = TempDir::new();
    let _seen = fake_app(
        &dir.socket(),
        Backend::Answer(decision(Decision::Other {
            text: "Neither, use C".to_owned(),
        })),
    );
    let payload = fixture("PermissionRequest-AskUserQuestion.json");
    let (output, elapsed) = run(permission_hook(&dir.0, &dir.socket()), &payload);
    assert!(elapsed < PROMPTLY, "took {elapsed:?}");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let sent: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    let mut input = sent["tool_input"].clone();
    input["answers"] = serde_json::json!({ "Question 1?": "Neither, use C" });
    assert_eq!(
        printed,
        serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": { "behavior": "allow", "updatedInput": input }
            }
        })
    );
}

/// An option the question does not offer, blank words, or allow on a question, fall back to the
/// session's own prompt.
#[test]
fn any_other_answer_on_a_question_is_no_decision() {
    for answer in [
        Decision::Answer {
            option: "Option Z".to_owned(),
        },
        Decision::Other {
            text: "  ".to_owned(),
        },
        Decision::Allow,
    ] {
        let dir = TempDir::new();
        let _seen = fake_app(&dir.socket(), Backend::Answer(decision(answer)));
        let (output, _) = run(
            permission_hook(&dir.0, &dir.socket()),
            &fixture("PermissionRequest-AskUserQuestion.json"),
        );
        assert_printed(&output, "{}");
    }
}

/// One button cannot answer several questions or several choices: such a call is never held,
/// `{}` at once, and its attention is sent without a request.
#[test]
fn an_ask_user_question_one_button_cannot_answer_is_never_held() {
    let mut payload: serde_json::Value =
        serde_json::from_slice(&fixture("PermissionRequest-AskUserQuestion.json")).unwrap();
    let asked = payload["tool_input"]["questions"][0].clone();
    let mut several = payload.clone();
    several["tool_input"]["questions"] = serde_json::json!([asked.clone(), asked]);
    payload["tool_input"]["questions"][0]["multiSelect"] = serde_json::json!(true);
    for payload in [several, payload] {
        let dir = TempDir::new();
        let seen = fake_app(&dir.socket(), Backend::Silent);
        let (output, elapsed) = run(
            permission_hook(&dir.0, &dir.socket()),
            &serde_json::to_vec(&payload).unwrap(),
        );
        assert_printed(&output, "{}");
        assert!(elapsed < PROMPTLY, "took {elapsed:?}");
        let batch = batch(&seen);
        assert_eq!(batch.request, None);
        assert_eq!(batch.messages.len(), 1);
    }
}

/// A tool that imports Claude Code's hooks may not show a prompt of its own while the hook runs:
/// never held.
#[test]
fn another_tool_is_never_held() {
    let dir = TempDir::new();
    let seen = fake_app(&dir.socket(), Backend::Silent);
    let mut command = permission_hook(&dir.0, &dir.socket());
    command.env_remove("CLAUDE_PID");
    let (output, elapsed) = run(command, &fixture("PermissionRequest-Bash.json"));
    assert_printed(&output, "{}");
    assert!(elapsed < PROMPTLY, "took {elapsed:?}");
    assert_eq!(batch(&seen).request, None);
}

/// Sends `SIGTERM`, as Claude Code does when the user answers in the session.
fn terminate(child: &Child) {
    let status = Command::new("/bin/kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Answered in the session: Claude Code's `SIGTERM` ends the helper at once, printing nothing,
/// and the app sees the connection close.
#[test]
fn sigterm_ends_the_hold_silently() {
    let dir = TempDir::new();
    let seen = fake_app(&dir.socket(), Backend::Silent);
    let _guard = one_helper_at_a_time();
    let child = spawn(
        permission_hook(&dir.0, &dir.socket()),
        &fixture("PermissionRequest-Bash.json"),
    );
    assert_asks_about_its_attention(&batch(&seen));
    let signalled = Instant::now();
    terminate(&child);
    let output = child.wait_with_output().unwrap();
    assert!(
        signalled.elapsed() < PROMPTLY,
        "took {:?}",
        signalled.elapsed()
    );
    assert_eq!(output.status.signal(), Some(15), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(matches!(seen.recv_timeout(PROMPTLY), Ok(Seen::Closed)));
}

/// The ingest server with the app's permission decisions, on its own thread and runtime, as
/// the app runs it: each committed batch's sessions go to [`Decisions::sessions_changed`].
struct App {
    decisions: Decisions,
    pending: mpsc::Receiver<Vec<PendingDecision>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl App {
    fn start(dir: &TempDir) -> Self {
        let decisions = Decisions::new();
        let (sender, pending) = mpsc::channel();
        decisions.on_change(move |now, _| {
            let _ = sender.send(now);
        });
        let config = IngestConfig::new(dir.socket(), dir.0.join("nakama.db"));
        let server = IngestServer::bind(&config)
            .unwrap()
            .with_responder(decisions.responder());
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let changed = decisions.clone();
        let thread = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let on_change = move |states: Vec<SessionState>| changed.sessions_changed(&states);
            runtime
                .block_on(server.run(on_change, async move {
                    let _ = stopped.await;
                }))
                .unwrap();
        });
        Self {
            decisions,
            pending,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    /// Waits until the pending set is `count` long; returns it.
    fn wait_for(&self, count: usize) -> Vec<PendingDecision> {
        let deadline = Instant::now() + PROMPTLY;
        loop {
            let now = self.decisions.pending();
            if now.len() == count {
                return now;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "pending stayed at {now:?}");
            let _ = self
                .pending
                .recv_timeout(left.min(Duration::from_millis(100)));
        }
    }
}

/// Sends `event` to the app on `socket` as a producer would: one batch, no request.
fn send(socket: &Path, event: SessionEvent) {
    let mut stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    stream
        .write_all(&encode_batch(&Batch::from(event)).unwrap())
        .unwrap();
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts a held request against `app`; returns the running helper and its pending decision.
fn hold(app: &App, dir: &TempDir) -> (Child, PendingDecision, Instant) {
    let mut command = permission_hook(&dir.0, &dir.socket());
    command.env(HOLD_ENV, TEST_HOLD.as_millis().to_string());
    let started = Instant::now();
    let child = spawn(command, &fixture("PermissionRequest-Bash.json"));
    let pending = app.wait_for(1).remove(0);
    assert_eq!(pending.tool_name.as_deref(), Some("Bash"));
    assert_eq!(pending.agent_id, None);
    (child, pending, started)
}

/// Waits for the helper, which must end well before its hold.
fn finish(child: Child, started: Instant) -> Output {
    let output = child.wait_with_output().unwrap();
    assert!(started.elapsed() < PROMPTLY, "ran {:?}", started.elapsed());
    output
}

/// PRD 09 AC-1 end to end: the user allows and denies in the app; the helper prints the decision.
#[test]
fn the_app_allows_and_denies() {
    for (choice, expected) in [(Choice::Allow, ALLOW), (Choice::Deny, DENY)] {
        let dir = TempDir::new();
        let app = App::start(&dir);
        let _guard = one_helper_at_a_time();
        let (child, pending, started) = hold(&app, &dir);
        app.decisions
            .decide(&pending.id, pending.wait, choice)
            .unwrap();
        let output = finish(child, started);
        assert_printed(&output, expected);
        app.wait_for(0);
        assert!(!dir.0.join(".claude").exists(), "no settings written");
    }
}

/// Answered in the session: `SIGTERM` closes the helper's connection, and the app takes the
/// decision off offer.
#[test]
fn sigterm_takes_the_decision_off_offer() {
    let dir = TempDir::new();
    let app = App::start(&dir);
    let _guard = one_helper_at_a_time();
    let (child, pending, started) = hold(&app, &dir);
    terminate(&child);
    let output = finish(child, started);
    assert!(output.stdout.is_empty(), "{output:?}");
    app.wait_for(0);
    assert!(
        app.decisions
            .decide(&pending.id, pending.wait, Choice::Allow)
            .is_err()
    );
}

/// Answered elsewhere, and the helper still waiting (Claude Code did not end it): the session's
/// next event ends the hold with `{}`.
#[test]
fn the_sessions_next_event_ends_the_hold() {
    let dir = TempDir::new();
    let app = App::start(&dir);
    let _guard = one_helper_at_a_time();
    let (child, pending, started) = hold(&app, &dir);
    let turn_end = SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: "turn-end".to_owned(),
        timestamp: nakama_schema::Timestamp::now(),
        session: pending.session.clone(),
        tool: nakama_schema::ReportingTool::ClaudeCode,
        pid: None,
        cwd: None,
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::TurnFinished(TurnFinished::default()),
    };
    send(&dir.socket(), turn_end);
    let output = finish(child, started);
    assert_printed(&output, "{}");
    app.wait_for(0);
}
