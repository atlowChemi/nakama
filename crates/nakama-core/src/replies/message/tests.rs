//! RPL-3's tests: the line format, what reaches the socket (and that the messaging token never
//! does), that only the session's own socket is posted to, and each way a socket can be missing
//! or unusable.

use std::future::Future;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::{
    MAX_CHARS, MessageError, MessageErrorKind, TIMEOUT, check_socket, message_line, named_pid,
    post, post_to, post_within, validate,
};

/// This test process's PID: the agent PID of every inbox it listens on itself.
fn own_pid() -> u32 {
    std::process::id()
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

/// A listening socket named after this process, in a folder of its own, standing in for a
/// session's inbox.
struct Inbox {
    _dir: TempDir,
    path: PathBuf,
    listener: UnixListener,
}

impl Inbox {
    fn new() -> Self {
        Self::named(&format!("{}.sock", own_pid()))
    }

    fn named(name: &str) -> Self {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().join(name);
        let listener = UnixListener::bind(&path).expect("bind the inbox socket");
        Self {
            _dir: dir,
            path,
            listener,
        }
    }

    fn path_str(&self) -> &str {
        self.path.to_str().expect("a UTF-8 temporary path")
    }

    /// The bytes of the next connection, up to the end of its stream.
    fn receive(&self) -> String {
        let (mut conn, _) = self.listener.accept().expect("a connection");
        let mut received = String::new();
        conn.read_to_string(&mut received)
            .expect("read the connection");
        received
    }

    /// Whether any connection is waiting, without waiting for one.
    fn has_connection(&self) -> bool {
        self.listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let waiting = self.listener.accept().is_ok();
        self.listener
            .set_nonblocking(false)
            .expect("blocking listener");
        waiting
    }
}

/// The content a posted line carries, checking the line's shape on the way.
fn content_of(line: &str) -> String {
    let body = line
        .strip_suffix('\n')
        .expect("the line ends with a newline");
    assert!(!body.contains(['\n', '\r']), "one line: {line:?}");
    let value: Value = serde_json::from_str(body).expect("the line is JSON");
    assert_eq!(value["type"], "user");
    assert_eq!(value["message"]["role"], "user");
    assert_eq!(
        value.as_object().map(serde_json::Map::len),
        Some(2),
        "{value}"
    );
    assert_eq!(
        value["message"].as_object().map(serde_json::Map::len),
        Some(2),
        "{value}"
    );
    value["message"]["content"]
        .as_str()
        .expect("text content")
        .to_owned()
}

#[test]
fn the_line_is_the_documented_format() {
    assert_eq!(
        message_line("Please also run the tests"),
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"Please also run the tests\"}}\n"
    );
}

#[test]
fn the_line_keeps_any_text_on_one_line() {
    for text in [
        "two\nlines",
        "carriage\r\nreturn",
        "quotes \" and \\ backslashes",
        "tab\tand \u{0} nul",
        "line and paragraph separators \u{2028} \u{2029}",
        "emoji 🦀 and accents é",
        "{\"type\":\"user\"}\n{\"type\":\"user\"}",
        "  leading and trailing spaces  ",
    ] {
        let line = message_line(text);
        assert_eq!(content_of(&line), text);
        assert_eq!(line.matches('\n').count(), 1, "{line:?}");
    }
}

#[test]
fn the_line_matches_a_json_encoder() {
    let text = "Allow it?\n- yes\n- no";
    let expected = json!({"type": "user", "message": {"role": "user", "content": text}});
    let line = message_line(text);
    let parsed: Value = serde_json::from_str(line.trim_end()).expect("JSON");
    assert_eq!(parsed, expected);
}

#[test]
fn a_message_reaches_the_socket_as_exactly_one_line() {
    let inbox = Inbox::new();
    block_on(post(
        Some(inbox.path_str()),
        Some(own_pid()),
        "Looks good, go ahead",
    ))
    .expect("posted");
    assert_eq!(inbox.receive(), message_line("Looks good, go ahead"));
}

#[test]
fn messages_arrive_in_order_and_duplicates_are_sent_again() {
    let inbox = Inbox::new();
    block_on(async {
        for text in ["first", "second", "second"] {
            post_to(&inbox.path, own_pid(), text).await.expect("posted");
        }
    });
    let received: Vec<String> = (0..3).map(|_| inbox.receive()).collect();
    assert_eq!(
        received,
        [
            message_line("first"),
            message_line("second"),
            message_line("second")
        ]
    );
    assert!(!inbox.has_connection(), "one connection per message");
}

/// Set in a child of [`the_token_never_appears`]: the socket it posts to.
const CHILD_SOCKET: &str = "NAKAMA_TEST_MESSAGE_SOCKET";
/// Set with [`CHILD_SOCKET`]: the PID listening on it (the parent's).
const CHILD_AGENT_PID: &str = "NAKAMA_TEST_MESSAGE_AGENT_PID";
const TOKEN: &str = "messaging-token-value-never-posted";

/// Runs this test again as a child process with Claude Code's messaging variables set, as they
/// are when a session starts Nakama, and checks what the child posts.
#[test]
fn the_token_never_appears() {
    if let Ok(socket) = std::env::var(CHILD_SOCKET) {
        let pid = std::env::var(CHILD_AGENT_PID)
            .expect("the agent PID")
            .parse()
            .expect("a PID");
        block_on(post_to(Path::new(&socket), pid, "hello from the child")).expect("posted");
        return;
    }
    let inbox = Inbox::new();
    // The session's own socket, in the environment: never used, as the record names the inbox.
    let decoy = Inbox::new();
    let status = Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "replies::message::tests::the_token_never_appears",
            "--quiet",
        ])
        .env(CHILD_SOCKET, &inbox.path)
        .env(CHILD_AGENT_PID, own_pid().to_string())
        .env("CLAUDE_CODE_MESSAGING_TOKEN", TOKEN)
        .env("CLAUDE_CODE_MESSAGING_SOCKET", &decoy.path)
        .stdout(Stdio::null())
        .status()
        .expect("run the child");
    assert!(status.success(), "{status}");

    let received = inbox.receive();
    assert!(!received.contains(TOKEN), "{received:?}");
    assert!(!received.contains("TOKEN"), "{received:?}");
    // No auth line before the message: the whole stream is the one line.
    assert_eq!(received, message_line("hello from the child"));
    assert!(!inbox.has_connection());
    assert!(
        !decoy.has_connection(),
        "the environment's socket is unused"
    );
}

#[test]
fn a_record_without_a_socket_or_pid_is_an_error() {
    let inbox = Inbox::new();
    for (socket, pid) in [
        (None, Some(own_pid())),
        (Some(""), Some(own_pid())),
        (Some("inbox.sock"), Some(own_pid())),
        (Some("cc-socks/1.sock"), Some(1)),
        (Some(inbox.path_str()), None),
    ] {
        let err = block_on(post(socket, pid, "hello")).expect_err("no socket");
        assert!(matches!(err, MessageError::NoSocket), "{socket:?}: {err:?}");
    }
    assert!(!inbox.has_connection());
    assert_eq!(
        MessageError::NoSocket.to_string(),
        "the session has no inbox socket"
    );
}

#[test]
fn the_socket_must_be_named_after_the_agent() {
    assert_eq!(named_pid(Path::new("/tmp/cc-socks/4242.sock")), Some(4242));
    for name in [
        "/tmp/cc-socks/4242",
        "/tmp/cc-socks/04242.sock",
        "/tmp/cc-socks/+4242.sock",
        "/tmp/cc-socks/-1.sock",
        "/tmp/cc-socks/.sock",
        "/tmp/cc-socks/42a.sock",
        "/tmp/cc-socks/4294967296.sock",
        "/tmp/cc-socks/agent.sock",
    ] {
        assert_eq!(named_pid(Path::new(name)), None, "{name}");
    }

    // A live socket of this user's, but named after another PID than the session's agent: a
    // stale record, or a forged one. Nothing connects.
    let inbox = Inbox::new();
    let err = block_on(post_to(&inbox.path, own_pid() + 1, "hello")).expect_err("wrong PID");
    assert!(
        matches!(&err, MessageError::WrongSession(p) if *p == inbox.path),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        format!(
            "{} is not the session's own inbox socket",
            inbox.path.display()
        )
    );
    assert!(!inbox.has_connection(), "nothing connected");

    let other = Inbox::named("ssh-agent.sock");
    let err = block_on(post_to(&other.path, own_pid(), "hello")).expect_err("not a PID");
    assert!(matches!(err, MessageError::WrongSession(_)), "{err:?}");
    assert!(!other.has_connection(), "nothing connected");
}

#[test]
fn the_listening_process_must_be_the_agent() {
    // Named after PID 1, but this process listens on it: the kernel's credentials tell.
    let inbox = Inbox::named("1.sock");
    let err = block_on(post_to(&inbox.path, 1, "hello")).expect_err("another process");
    assert!(matches!(err, MessageError::WrongSession(_)), "{err:?}");
    // It connected to check, and closed without writing anything.
    assert_eq!(inbox.receive(), "");
}

/// Set in a child of [`a_socket_swapped_after_the_check_is_caught`]: where it listens.
const CHILD_LISTEN: &str = "NAKAMA_TEST_MESSAGE_LISTEN";

/// Another process's socket, linked in place of the session's after the file checks pass: the
/// connection follows the link, and the credentials check refuses it before writing.
#[test]
fn a_socket_swapped_after_the_check_is_caught() {
    if let Ok(path) = std::env::var(CHILD_LISTEN) {
        let listener = UnixListener::bind(&path).expect("bind");
        println!("ready");
        std::io::stdout().flush().expect("flush");
        let (mut conn, _) = listener.accept().expect("a connection");
        let mut received = Vec::new();
        conn.read_to_end(&mut received).expect("read");
        println!("received {}", received.len());
        return;
    }
    let dir = tempfile::tempdir().expect("temporary folder");
    let other = dir.path().join("other.sock");
    let mut child = Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "replies::message::tests::a_socket_swapped_after_the_check_is_caught",
            "--quiet",
            "--nocapture",
        ])
        .env(CHILD_LISTEN, &other)
        .stdout(Stdio::piped())
        .spawn()
        .expect("run the child");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    assert!(
        lines.any(|line| line.is_ok_and(|line| line == "ready")),
        "the child listens"
    );

    let inbox = Inbox::new();
    let err = block_on(post_within(
        &inbox.path,
        own_pid(),
        "hello",
        TIMEOUT,
        || {
            std::fs::remove_file(&inbox.path).expect("remove the session's socket");
            std::os::unix::fs::symlink(&other, &inbox.path).expect("link the other socket");
        },
    ))
    .expect_err("swapped");
    assert!(matches!(err, MessageError::WrongSession(_)), "{err:?}");

    // Read the child's output to its end, so it can finish writing it.
    let rest: Vec<String> = lines.map_while(Result::ok).collect();
    let report = rest.iter().find(|line| line.starts_with("received "));
    assert_eq!(
        report.map(String::as_str),
        Some("received 0"),
        "nothing was written"
    );
    assert!(child.wait().expect("the child").success());
}

#[test]
fn a_missing_socket_is_a_clear_error() {
    let dir = tempfile::tempdir().expect("temporary folder");
    let path = dir.path().join("4242.sock");
    let err = block_on(post(path.to_str(), Some(4242), "hello")).expect_err("missing");
    assert!(
        matches!(&err, MessageError::SocketMissing(p) if *p == path),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        format!("the session's inbox socket {} is missing", path.display())
    );
    // Nor when its folder is gone too.
    let gone = dir.path().join("no-such-folder").join("1.sock");
    let err = block_on(post_to(&gone, 1, "hello")).expect_err("missing");
    assert!(matches!(err, MessageError::SocketMissing(_)), "{err:?}");
}

#[test]
fn a_socket_nobody_listens_on_is_an_error() {
    let Inbox {
        _dir: dir,
        path,
        listener,
    } = Inbox::new();
    // The session's process is gone: its socket file stays behind.
    drop(listener);
    assert!(path.exists());
    let err = block_on(post_to(&path, own_pid(), "hello")).expect_err("not listening");
    assert!(matches!(err, MessageError::NotAccepting(_)), "{err:?}");
    assert!(
        err.to_string().ends_with("is not accepting messages"),
        "{err}"
    );
    drop(dir);
}

#[test]
fn only_a_socket_of_this_users_is_posted_to() {
    let inbox = Inbox::new();
    let pid = own_pid();
    for kind in ["file", "folder", "link"] {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().join(format!("{pid}.sock"));
        match kind {
            "file" => std::fs::write(&path, "").expect("a regular file"),
            "folder" => std::fs::create_dir(&path).expect("a folder"),
            _ => std::os::unix::fs::symlink(&inbox.path, &path).expect("a link to a live socket"),
        }
        let err = block_on(post_to(&path, pid, "hello")).expect_err("not a socket");
        assert!(
            matches!(&err, MessageError::NotASocket(p) if *p == path),
            "{kind}: {err:?}"
        );
    }
    assert!(!inbox.has_connection(), "the link was not followed");

    let uid = rustix::process::geteuid().as_raw();
    check_socket(&inbox.path, uid).expect("this user's socket");
    let err = check_socket(&inbox.path, uid + 1).expect_err("another user's socket");
    assert!(matches!(err, MessageError::NotASocket(_)), "{err:?}");
}

#[test]
fn a_blank_message_is_not_sent() {
    let inbox = Inbox::new();
    for text in ["", " ", "\n\t "] {
        let err = block_on(post_to(&inbox.path, own_pid(), text)).expect_err("blank");
        assert!(matches!(err, MessageError::Empty), "{err:?}");
    }
    assert!(!inbox.has_connection(), "nothing connected");
}

#[test]
fn a_session_that_never_reads_times_out() {
    let inbox = Inbox::new();
    // Larger than a Unix socket's buffers, so the write blocks on a reader that never reads.
    let text = "x".repeat(4 << 20);
    let err = block_on(post_within(
        &inbox.path,
        own_pid(),
        &text,
        Duration::from_millis(100),
        || {},
    ))
    .expect_err("timed out");
    assert!(matches!(err, MessageError::TimedOut(_)), "{err:?}");
}

#[test]
fn a_session_that_closes_early_is_an_error() {
    let inbox = Inbox::new();
    let path = inbox.path.clone();
    let reader = std::thread::spawn(move || {
        let (mut conn, _) = inbox.listener.accept().expect("a connection");
        // Hang up only once the write has begun, so the credentials were read first.
        let mut first = [0_u8; 1];
        conn.read_exact(&mut first).expect("the line's first byte");
        drop(conn);
        inbox
    });
    // The peer closes partway through a line larger than any socket buffer: the write fails, and
    // says why.
    let text = "y".repeat(4 << 20);
    let err = block_on(post_within(
        &path,
        own_pid(),
        &text,
        Duration::from_secs(5),
        || {},
    ))
    .expect_err("closed");
    assert!(
        matches!(err, MessageError::Write(_, _)),
        "{err:?}: the peer closed the connection"
    );
    assert!(
        err.may_have_arrived(),
        "part of the line may have been read"
    );
    assert!(std::error::Error::source(&err).is_some());
    drop(reader.join());
}

/// RPL-4 review: an I/O error before the line is written means nothing was sent.
#[test]
fn a_connection_this_user_may_not_make_fails_before_writing() {
    use std::os::unix::fs::PermissionsExt;
    let inbox = Inbox::new();
    // This user's socket, but without write permission: connecting is refused (EACCES).
    std::fs::set_permissions(&inbox.path, std::fs::Permissions::from_mode(0o000))
        .expect("take the socket's permissions away");
    let err = block_on(post_to(&inbox.path, own_pid(), "hello")).expect_err("no permission");
    std::fs::set_permissions(&inbox.path, std::fs::Permissions::from_mode(0o700)).ok();
    assert!(matches!(err, MessageError::Io(_, _)), "{err:?}");
    assert!(!err.may_have_arrived(), "nothing was written");
    assert!(!inbox.has_connection(), "nothing connected");
}

#[test]
fn only_a_timeout_or_a_failed_write_may_have_arrived() {
    let path = PathBuf::from("/tmp/1.sock");
    let io = || std::io::Error::other("x");
    assert!(MessageError::TimedOut(path.clone()).may_have_arrived());
    assert!(MessageError::Write(path.clone(), io()).may_have_arrived());
    for error in [
        MessageError::NoSocket,
        MessageError::Empty,
        MessageError::TooLong,
        MessageError::WrongSession(path.clone()),
        MessageError::SocketMissing(path.clone()),
        MessageError::NotASocket(path.clone()),
        MessageError::NotAccepting(path.clone()),
        MessageError::Io(path, io()),
    ] {
        assert!(!error.may_have_arrived(), "{error:?}");
    }
}

/// RPL-4 review: the composer's cap holds in the backend too, counted in characters.
#[test]
fn a_message_is_checked_for_blank_and_length() {
    assert!(matches!(validate(" \n"), Err(MessageError::Empty)));
    assert!(validate(&"é".repeat(MAX_CHARS)).is_ok());
    assert!(matches!(
        validate(&"é".repeat(MAX_CHARS + 1)),
        Err(MessageError::TooLong)
    ));
}

#[test]
fn a_large_message_is_posted_whole() {
    let inbox = Inbox::new();
    let path = inbox.path.clone();
    let text = "z".repeat(1 << 20);
    let reader = std::thread::spawn(move || inbox.receive());
    block_on(post_to(&path, own_pid(), &text)).expect("posted");
    let received = reader.join().expect("the reader");
    assert_eq!(content_of(&received), text);
}

/// RPL-4: the composer checks the inbox before offering itself, without posting anything.
#[test]
fn the_check_finds_the_same_errors_without_posting() {
    let inbox = Inbox::new();
    assert!(super::check(Some(inbox.path_str()), Some(own_pid())).is_ok());
    inbox.listener.set_nonblocking(true).expect("non-blocking");
    assert!(inbox.listener.accept().is_err(), "the check connected");

    let kind =
        |socket: Option<&str>, pid: Option<u32>| super::check(socket, pid).unwrap_err().kind();
    assert_eq!(kind(None, Some(own_pid())), MessageErrorKind::NoSocket);
    assert_eq!(
        kind(Some(inbox.path_str()), None),
        MessageErrorKind::NoSocket
    );
    assert_eq!(
        kind(Some("relative.sock"), Some(own_pid())),
        MessageErrorKind::NoSocket
    );
    assert_eq!(
        kind(Some(inbox.path_str()), Some(own_pid() + 1)),
        MessageErrorKind::WrongSession
    );
    let gone = inbox.path.clone();
    drop(inbox);
    std::fs::remove_file(&gone).ok();
    assert_eq!(
        kind(gone.to_str(), Some(own_pid())),
        MessageErrorKind::SocketMissing
    );
}

#[test]
fn each_error_has_its_kind() {
    let path = PathBuf::from("/tmp/1.sock");
    let cases = [
        (MessageError::NoSocket, "no_socket"),
        (MessageError::Empty, "empty"),
        (MessageError::TooLong, "too_long"),
        (MessageError::WrongSession(path.clone()), "wrong_session"),
        (MessageError::SocketMissing(path.clone()), "socket_missing"),
        (MessageError::NotASocket(path.clone()), "not_a_socket"),
        (MessageError::NotAccepting(path.clone()), "not_accepting"),
        (MessageError::TimedOut(path.clone()), "timed_out"),
        (
            MessageError::Io(path.clone(), std::io::Error::other("x")),
            "io",
        ),
        (
            MessageError::Write(path, std::io::Error::other("x")),
            "write",
        ),
    ];
    for (error, kind) in cases {
        assert_eq!(serde_json::to_value(error.kind()).unwrap(), json!(kind));
    }
}
