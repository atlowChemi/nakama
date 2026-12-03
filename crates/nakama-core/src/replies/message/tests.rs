//! RPL-3's tests: the line format, what reaches the socket (and that the messaging token never
//! does), and each way a socket can be missing or unusable.

use std::io::Read;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::{MessageError, check_socket, message_line, post, post_to, post_within};

/// A listening socket in a folder of its own, standing in for a session's inbox.
struct Inbox {
    _dir: TempDir,
    path: PathBuf,
    listener: UnixListener,
}

impl Inbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().join("inbox.sock");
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
    post(Some(inbox.path_str()), "Looks good, go ahead").expect("posted");
    assert_eq!(inbox.receive(), message_line("Looks good, go ahead"));
}

#[test]
fn messages_arrive_in_order_and_duplicates_are_sent_again() {
    let inbox = Inbox::new();
    for text in ["first", "second", "second"] {
        post_to(&inbox.path, text).expect("posted");
    }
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

/// Set in the child of [`the_token_never_appears`]: the socket it posts to.
const CHILD_SOCKET: &str = "NAKAMA_TEST_MESSAGE_SOCKET";
const TOKEN: &str = "messaging-token-value-never-posted";

/// Runs this test again as a child process with Claude Code's messaging variables set, as they
/// are when a session starts Nakama, and checks what the child posts.
#[test]
fn the_token_never_appears() {
    if let Ok(socket) = std::env::var(CHILD_SOCKET) {
        post_to(Path::new(&socket), "hello from the child").expect("posted");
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
fn a_record_without_a_socket_is_an_error() {
    for socket in [None, Some(""), Some("inbox.sock"), Some("cc-socks/1.sock")] {
        let err = post(socket, "hello").expect_err("no socket");
        assert!(matches!(err, MessageError::NoSocket), "{socket:?}: {err:?}");
    }
    assert_eq!(
        MessageError::NoSocket.to_string(),
        "the session has no inbox socket"
    );
}

#[test]
fn a_missing_socket_is_a_clear_error() {
    let dir = tempfile::tempdir().expect("temporary folder");
    let path = dir.path().join("4242.sock");
    let err = post(path.to_str(), "hello").expect_err("missing");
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
    let err = post_to(&gone, "hello").expect_err("missing");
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
    let err = post_to(&path, "hello").expect_err("not listening");
    assert!(matches!(err, MessageError::NotListening(_)), "{err:?}");
    drop(dir);
}

#[test]
fn only_a_socket_of_this_users_is_posted_to() {
    let inbox = Inbox::new();
    let dir = tempfile::tempdir().expect("temporary folder");

    let file = dir.path().join("file.sock");
    std::fs::write(&file, "").expect("a regular file");
    let folder = dir.path().join("folder.sock");
    std::fs::create_dir(&folder).expect("a folder");
    let link = dir.path().join("link.sock");
    std::os::unix::fs::symlink(&inbox.path, &link).expect("a link to a live socket");

    for path in [&file, &folder, &link] {
        let err = post_to(path, "hello").expect_err("not a socket");
        assert!(
            matches!(&err, MessageError::NotASocket(p) if p == path),
            "{err:?}"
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
        let err = post_to(&inbox.path, text).expect_err("blank");
        assert!(matches!(err, MessageError::Empty), "{err:?}");
    }
    assert!(!inbox.has_connection(), "nothing connected");
}

#[test]
fn a_session_that_never_reads_times_out() {
    let inbox = Inbox::new();
    // Larger than a Unix socket's buffers, so the write blocks on a reader that never reads.
    let text = "x".repeat(4 << 20);
    let err = post_within(&inbox.path, &text, Duration::from_millis(100)).expect_err("timed out");
    assert!(matches!(err, MessageError::TimedOut(_)), "{err:?}");
}

#[test]
fn a_session_that_closes_early_is_an_error() {
    let inbox = Inbox::new();
    let path = inbox.path.clone();
    let reader = std::thread::spawn(move || {
        let (conn, _) = inbox.listener.accept().expect("a connection");
        drop(conn);
        inbox
    });
    // The peer closes before reading a large line: the write fails, and says why.
    let text = "y".repeat(4 << 20);
    let err = post_within(&path, &text, Duration::from_secs(5)).expect_err("closed");
    assert!(
        matches!(err, MessageError::Io(_, _)),
        "{err:?}: the peer closed the connection"
    );
    assert!(std::error::Error::source(&err).is_some());
    drop(reader.join());
}

#[test]
fn a_large_message_is_posted_whole() {
    let inbox = Inbox::new();
    let path = inbox.path.clone();
    let text = "z".repeat(1 << 20);
    let reader = std::thread::spawn(move || inbox.receive());
    post_to(&path, &text).expect("posted");
    let received = reader.join().expect("the reader");
    assert_eq!(content_of(&received), text);
}
