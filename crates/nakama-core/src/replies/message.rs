//! Messages to a Claude Code session's inbox socket (RPL-3, PRD 09 FR-7 to FR-9).
//!
//! Every Claude Code session listens on an inbox socket, the one cross-session messaging uses,
//! named after the PID of the Claude Code process that owns it (`/tmp/cc-socks/<pid>.sock`), and
//! names it in its hooks' environment as `CLAUDE_CODE_MESSAGING_SOCKET`. The helper captures that
//! path when it belongs to the hook's own session (PRD 04 FR-6, FR-14) and the session record
//! keeps it with the agent's PID. Nakama never derives the path itself: [`post`] takes both from
//! the record.
//!
//! A message is one newline-delimited JSON line, [`message_line`]:
//! `{"type":"user","message":{"role":"user","content":"…"}}`. The format is known from Claude
//! Code's own debug output and community use, not from Anthropic's docs, so this module is the only
//! place that knows it. `docs/probes/scripts/message-harness.sh` posts one through this module to a
//! real session; run it on each new Claude Code version.
//!
//! The line goes only to the session's own socket. A path in the record could be stale or forged
//! (any event on Nakama's socket can carry one), and a socket path names a file, not a process. So
//! the socket's file name must be `<agent PID>.sock`, the file must be a socket this user owns, and
//! once connected, the kernel's credentials for the listening end must name that PID and this user
//! ([`MessageError::WrongSession`]). The last check is what counts: it holds even when the file was
//! swapped for a link to another socket between the first checks and the connection. A PID can be
//! reused, so callers post only to sessions that are still live.
//!
//! Nakama posts as an ordinary peer: it connects, writes the line and closes. It never sends the
//! session's `CLAUDE_CODE_MESSAGING_TOKEN`, which would make the message count as the session's
//! own child process and skip the holds that protect sessions running without permission
//! prompts. This module reads no environment variable at all, so a token Nakama inherited (from a
//! session that started it) cannot leak into a message either.
//!
//! The socket answers nothing, so a posted message is only **Sent**: it is **Delivered** once it
//! shows in the transcript (RPL-4). Nothing here is stored, retried or deduplicated: each call
//! is one connection carrying one line, and two calls are two messages, in call order.

use std::fmt;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;

/// The longest a message takes, from checking the socket to the session taking the line. A
/// session reads its inbox at once, so only a stuck session gets near it.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// The longest message the composer sends, in characters (Unicode scalar values), checked by
/// [`validate`]. The webview counts UTF-16 units against the same number, so anything it lets
/// through is under this cap too.
pub const MAX_CHARS: usize = 20_000;

/// Why a message could not be posted. Each one means the message was not sent, except
/// [`MessageError::TimedOut`] and [`MessageError::Write`]: the session may have taken it
/// ([`MessageError::may_have_arrived`]).
#[derive(Debug)]
#[non_exhaustive]
pub enum MessageError {
    /// The session record has no usable inbox socket path or no agent PID: the helper never
    /// captured them (the variable was missing or inherited from another session), or the path is
    /// not absolute.
    NoSocket,
    /// The message is empty or only whitespace.
    Empty,
    /// The message is longer than [`MAX_CHARS`] ([`validate`]).
    TooLong,
    /// The socket is not the session's own: its file name is not `<agent PID>.sock`, or the
    /// process listening on it is not the agent's, or runs as another user.
    WrongSession(PathBuf),
    /// Nothing exists at the socket's path: the session ended, or never had this socket.
    SocketMissing(PathBuf),
    /// The path is not a socket this user owns (a regular file, a symbolic link, or another
    /// user's socket).
    NotASocket(PathBuf),
    /// The socket refused the connection: nothing listens on it any more (the session's process
    /// is gone), or its queue of connections is full.
    NotAccepting(PathBuf),
    /// The message took longer than [`TIMEOUT`].
    TimedOut(PathBuf),
    /// Any other failure before the line was written: reading the socket file, connecting, or
    /// reading the listener's credentials. Nothing was sent.
    Io(PathBuf, io::Error),
    /// Writing the line failed after connecting: the session may have taken some or all of it.
    Write(PathBuf, io::Error),
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSocket => f.write_str("the session has no inbox socket"),
            Self::Empty => f.write_str("the message is empty"),
            Self::TooLong => write!(f, "the message is longer than {MAX_CHARS} characters"),
            Self::WrongSession(path) => write!(
                f,
                "{} is not the session's own inbox socket",
                path.display()
            ),
            Self::SocketMissing(path) => {
                write!(
                    f,
                    "the session's inbox socket {} is missing",
                    path.display()
                )
            }
            Self::NotASocket(path) => write!(
                f,
                "the session's inbox socket {} is not a socket of this user's",
                path.display()
            ),
            Self::NotAccepting(path) => write!(
                f,
                "the session's inbox socket {} is not accepting messages",
                path.display()
            ),
            Self::TimedOut(path) => write!(
                f,
                "the session did not take the message on its inbox socket {} in time",
                path.display()
            ),
            Self::Io(path, err) => write!(
                f,
                "could not post to the session's inbox socket {}: {err}",
                path.display()
            ),
            Self::Write(path, err) => write!(
                f,
                "writing to the session's inbox socket {} failed: {err}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for MessageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, err) | Self::Write(_, err) => Some(err),
            _ => None,
        }
    }
}

/// What kind of [`MessageError`] it was, without the path or the I/O error: for the UI, which
/// shows "Messaging unavailable" with the reason (PRD 09 FR-10, FR-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MessageErrorKind {
    /// [`MessageError::NoSocket`].
    NoSocket,
    /// [`MessageError::Empty`].
    Empty,
    /// [`MessageError::TooLong`].
    TooLong,
    /// [`MessageError::WrongSession`].
    WrongSession,
    /// [`MessageError::SocketMissing`].
    SocketMissing,
    /// [`MessageError::NotASocket`].
    NotASocket,
    /// [`MessageError::NotAccepting`].
    NotAccepting,
    /// [`MessageError::TimedOut`].
    TimedOut,
    /// [`MessageError::Io`].
    Io,
    /// [`MessageError::Write`].
    Write,
}

impl MessageError {
    /// What kind of error this is.
    #[must_use]
    pub const fn kind(&self) -> MessageErrorKind {
        match self {
            Self::NoSocket => MessageErrorKind::NoSocket,
            Self::Empty => MessageErrorKind::Empty,
            Self::TooLong => MessageErrorKind::TooLong,
            Self::WrongSession(_) => MessageErrorKind::WrongSession,
            Self::SocketMissing(_) => MessageErrorKind::SocketMissing,
            Self::NotASocket(_) => MessageErrorKind::NotASocket,
            Self::NotAccepting(_) => MessageErrorKind::NotAccepting,
            Self::TimedOut(_) => MessageErrorKind::TimedOut,
            Self::Io(..) => MessageErrorKind::Io,
            Self::Write(..) => MessageErrorKind::Write,
        }
    }

    /// Whether the session may have taken the message despite this error: the post timed out, or
    /// failed while writing the line. Every other error means nothing was sent.
    #[must_use]
    pub const fn may_have_arrived(&self) -> bool {
        matches!(self, Self::TimedOut(_) | Self::Write(..))
    }
}

/// Checks `text` before anything is recorded or posted.
///
/// # Errors
///
/// [`MessageError::Empty`] for a blank message, [`MessageError::TooLong`] for one longer than
/// [`MAX_CHARS`].
pub fn validate(text: &str) -> Result<(), MessageError> {
    if text.trim().is_empty() {
        return Err(MessageError::Empty);
    }
    if text.chars().nth(MAX_CHARS).is_some() {
        return Err(MessageError::TooLong);
    }
    Ok(())
}

/// The line posted for `text`: `{"type":"user","message":{"role":"user","content":text}}` and a
/// newline. JSON escaping keeps any newline in `text` inside the string, so the line ends at the
/// only newline character in it.
#[must_use]
pub fn message_line(text: &str) -> String {
    // `Value`'s `Display` escapes the string and cannot fail.
    let content = Value::from(text);
    format!(r#"{{"type":"user","message":{{"role":"user","content":{content}}}}}"#) + "\n"
}

/// Posts `text` to the session whose record holds `inbox_socket` and `agent_pid`.
///
/// # Errors
///
/// [`MessageError::NoSocket`] when the record has no absolute path or no PID, and every error of
/// [`post_to`].
pub async fn post(
    inbox_socket: Option<&str>,
    agent_pid: Option<u32>,
    text: &str,
) -> Result<(), MessageError> {
    let socket = inbox_socket
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or(MessageError::NoSocket)?;
    let agent_pid = agent_pid.ok_or(MessageError::NoSocket)?;
    post_to(socket, agent_pid, text).await
}

/// Whether the session whose record holds `inbox_socket` and `agent_pid` has an inbox Nakama
/// could post to now, without connecting to it: the path is absolute and named after the agent,
/// and a socket of this user's is there. It does not prove the session listens; only [`post`]
/// does.
///
/// # Errors
///
/// [`MessageError::NoSocket`], [`MessageError::WrongSession`] (the name),
/// [`MessageError::SocketMissing`], [`MessageError::NotASocket`] and [`MessageError::Io`].
pub fn check(inbox_socket: Option<&str>, agent_pid: Option<u32>) -> Result<(), MessageError> {
    let socket = inbox_socket
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or(MessageError::NoSocket)?;
    let agent_pid = agent_pid.ok_or(MessageError::NoSocket)?;
    if named_pid(socket) != Some(agent_pid) {
        return Err(MessageError::WrongSession(socket.to_owned()));
    }
    check_socket(socket, rustix::process::geteuid().as_raw())
}

/// Posts `text` as one [`message_line`] to the inbox socket at `socket`, which must be the one
/// the agent process `agent_pid` listens on. The whole post takes at most [`TIMEOUT`].
///
/// # Errors
///
/// [`MessageError::Empty`] for a blank message, and [`MessageError::WrongSession`] when the socket
/// is not the agent's (nothing is sent either way); then the socket's errors: it is missing, not a
/// socket this user owns, not accepting, too slow, another I/O error before the write, or a failed
/// write. It takes a message of any length: the composer's cap is [`validate`]'s.
pub async fn post_to(socket: &Path, agent_pid: u32, text: &str) -> Result<(), MessageError> {
    post_within(socket, agent_pid, text, TIMEOUT, || {}).await
}

/// [`post_to`], with `timeout` for the whole post, and `after_check` run between the file checks
/// and the connection (for tests).
async fn post_within(
    socket: &Path,
    agent_pid: u32,
    text: &str,
    timeout: Duration,
    after_check: impl FnOnce(),
) -> Result<(), MessageError> {
    if text.trim().is_empty() {
        return Err(MessageError::Empty);
    }
    if named_pid(socket) != Some(agent_pid) {
        return Err(MessageError::WrongSession(socket.to_owned()));
    }
    let uid = rustix::process::geteuid().as_raw();
    tokio::time::timeout(timeout, async {
        check_socket(socket, uid)?;
        after_check();
        send(socket, agent_pid, uid, text).await
    })
    .await
    .map_err(|_| MessageError::TimedOut(socket.to_owned()))?
}

/// Connects to `socket`, checks that `agent_pid` running as `uid` listens on it, and writes the
/// line. Dropping the stream closes it: the session reads the line, then the end of the stream.
/// Errors before the write are [`MessageError::Io`]; only the write's own is
/// [`MessageError::Write`].
async fn send(socket: &Path, agent_pid: u32, uid: u32, text: &str) -> Result<(), MessageError> {
    let io_error = |err| MessageError::Io(socket.to_owned(), err);
    let mut stream = UnixStream::connect(socket)
        .await
        .map_err(|err: io::Error| match err.kind() {
            io::ErrorKind::NotFound => MessageError::SocketMissing(socket.to_owned()),
            io::ErrorKind::ConnectionRefused => MessageError::NotAccepting(socket.to_owned()),
            _ => io_error(err),
        })?;
    let peer = stream.peer_cred().map_err(io_error)?;
    if peer.uid() != uid || peer.pid() != i32::try_from(agent_pid).ok() {
        return Err(MessageError::WrongSession(socket.to_owned()));
    }
    stream
        .write_all(message_line(text).as_bytes())
        .await
        .map_err(|err| MessageError::Write(socket.to_owned(), err))
}

/// The PID an inbox socket is named after: `<dir>/<pid>.sock`, in canonical decimal (no sign, no
/// leading zero). `None` for any other name.
fn named_pid(socket: &Path) -> Option<u32> {
    let digits = socket.file_name()?.to_str()?.strip_suffix(".sock")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: u32 = digits.parse().ok()?;
    (pid.to_string() == digits).then_some(pid)
}

/// Checks that `socket` is a socket owned by `uid`, without following a symbolic link.
fn check_socket(socket: &Path, uid: u32) -> Result<(), MessageError> {
    let meta = std::fs::symlink_metadata(socket).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => MessageError::SocketMissing(socket.to_owned()),
        _ => MessageError::Io(socket.to_owned(), err),
    })?;
    if meta.file_type().is_socket() && meta.uid() == uid {
        Ok(())
    } else {
        Err(MessageError::NotASocket(socket.to_owned()))
    }
}

#[cfg(test)]
mod tests;
