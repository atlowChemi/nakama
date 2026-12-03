//! Messages to a Claude Code session's inbox socket (RPL-3, PRD 09 FR-7 to FR-9).
//!
//! Every Claude Code session listens on an inbox socket, the one cross-session messaging uses,
//! and names it in its hooks' environment as `CLAUDE_CODE_MESSAGING_SOCKET`. The helper captures
//! that path when it belongs to the hook's own session (PRD 04 FR-6, FR-14) and the session
//! record keeps it. Nakama never derives the path itself: [`post`] takes it from the record.
//!
//! A message is one newline-delimited JSON line, [`message_line`]:
//! `{"type":"user","message":{"role":"user","content":"…"}}`. The format is known from Claude
//! Code's own debug output and community use, not from Anthropic's docs, so this module is the only
//! place that knows it. `docs/probes/scripts/message-harness.sh` posts one through this module to a
//! real session; run it on each new Claude Code version.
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
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

/// The longest a message waits for the session to take the line. A session reads its inbox at
/// once, so only a stuck session gets near it.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Why a message could not be posted. Each one means the message was not sent; the composer
/// shows "Messaging unavailable" (PRD 09 FR-13).
#[derive(Debug)]
#[non_exhaustive]
pub enum MessageError {
    /// The session record has no usable inbox socket path: the helper never captured one (the
    /// variable was missing or inherited from another session), or the path is not absolute.
    NoSocket,
    /// The message is empty or only whitespace.
    Empty,
    /// Nothing exists at the socket's path: the session ended, or never had this socket.
    SocketMissing(PathBuf),
    /// The path is not a socket this user owns (a regular file, a symbolic link, or another
    /// user's socket).
    NotASocket(PathBuf),
    /// The socket exists but nothing listens on it: the session's process is gone.
    NotListening(PathBuf),
    /// The session did not take the line within [`WRITE_TIMEOUT`].
    TimedOut(PathBuf),
    /// Any other failure to connect or write.
    Io(PathBuf, io::Error),
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSocket => f.write_str("the session has no inbox socket"),
            Self::Empty => f.write_str("the message is empty"),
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
            Self::NotListening(path) => write!(
                f,
                "nothing listens on the session's inbox socket {}",
                path.display()
            ),
            Self::TimedOut(path) => write!(
                f,
                "the session did not read its inbox socket {} in time",
                path.display()
            ),
            Self::Io(path, err) => write!(
                f,
                "could not post to the session's inbox socket {}: {err}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for MessageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, err) => Some(err),
            _ => None,
        }
    }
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

/// Posts `text` to the session whose record holds `inbox_socket`.
///
/// # Errors
///
/// [`MessageError::NoSocket`] when the record has no absolute path, and every error of
/// [`post_to`].
pub fn post(inbox_socket: Option<&str>, text: &str) -> Result<(), MessageError> {
    let socket = inbox_socket
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or(MessageError::NoSocket)?;
    post_to(socket, text)
}

/// Posts `text` as one [`message_line`] to the inbox socket at `socket`.
///
/// # Errors
///
/// [`MessageError::Empty`] for a blank message (nothing is sent), and the socket's errors: it is
/// missing, not a socket this user owns, not listening, too slow to read, or another I/O error.
pub fn post_to(socket: &Path, text: &str) -> Result<(), MessageError> {
    post_within(socket, text, WRITE_TIMEOUT)
}

/// [`post_to`], with `timeout` for the write.
fn post_within(socket: &Path, text: &str, timeout: Duration) -> Result<(), MessageError> {
    if text.trim().is_empty() {
        return Err(MessageError::Empty);
    }
    check_socket(socket, rustix::process::geteuid().as_raw())?;
    let mut stream = UnixStream::connect(socket).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => MessageError::SocketMissing(socket.to_owned()),
        io::ErrorKind::ConnectionRefused => MessageError::NotListening(socket.to_owned()),
        _ => MessageError::Io(socket.to_owned(), err),
    })?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|err| MessageError::Io(socket.to_owned(), err))?;
    stream
        .write_all(message_line(text).as_bytes())
        .map_err(|err| match err.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                MessageError::TimedOut(socket.to_owned())
            }
            _ => MessageError::Io(socket.to_owned(), err),
        })
    // Dropping the stream closes it: the session reads the line, then the end of the stream.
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
