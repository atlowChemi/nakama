//! Messages to a session from the composer (RPL-4, PRD 09 FR-9 to FR-13).
//!
//! [`send_message`] posts free text to a Claude Code session's inbox socket through the
//! [`Outbox`], which records it first so the conversation marks it "Sent from Nakama" once it
//! shows in the transcript. Whether it was **Delivered**, is **Waiting** in the session's queue
//! or was **Not delivered** is read from the open conversation by the webview: the socket
//! answers nothing.
//!
//! Only a session whose process runs, as far as Nakama follows it, is messaged: a PID can be
//! reused, so the post must not reach a process that is gone. [`messaging_status`] says whether
//! the composer can be offered, without posting anything; when it cannot, the composer shows
//! "Messaging unavailable" with the reason (FR-13) and the rest of the app works as before.
//!
//! Nakama posts as an ordinary peer (Q85): it never declares a permission class (`from-mode`),
//! never sends an auth line or the session's messaging token, and never asks for a permission
//! change this way. [`message::post`] writes only the documented user line.

use std::sync::Arc;

use nakama_core::replies::message::{self, MessageError, MessageErrorKind};
use nakama_core::replies::outbox::{Outbox, Sent};
use nakama_schema::{SessionKey, Source};
use serde::Serialize;
use specta::Type;
use tauri::State;

use crate::sessions::{Inbox, ProcessLiveness, SessionReader};

/// The outbox the composer sends through. Kept in Tauri's state; the conversations share it.
#[derive(Debug, Clone)]
pub struct Messages {
    outbox: Arc<Outbox>,
}

impl Messages {
    /// Sends through `outbox`.
    pub const fn new(outbox: Arc<Outbox>) -> Self {
        Self { outbox }
    }

    /// The outbox: quick replies (RPL-5) are sent through it too, so they are marked the same.
    pub(crate) fn outbox(&self) -> &Outbox {
        &self.outbox
    }
}

/// A message the session's inbox took: it is **Sent**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SentMessage {
    /// The text, as posted.
    pub text: String,
    /// When Nakama recorded it, just before posting, in milliseconds since the Unix epoch.
    #[specta(type = u32)]
    pub at_ms: i64,
}

impl From<Sent> for SentMessage {
    fn from(sent: Sent) -> Self {
        Self {
            text: sent.text,
            at_ms: sent.at_ms,
        }
    }
}

/// Why a session cannot be messaged, or why a message was not sent. Nothing was sent for any of
/// them except `timed_out` and `write_failed`, when the session may still have taken it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessagingError {
    /// Sessions are unavailable or could not be read.
    Unavailable,
    /// Nakama has no such session.
    NoSession,
    /// Only Claude Code sessions take messages.
    NotClaudeCode,
    /// The session's process is not known to run.
    NotLive,
    /// The session reported no inbox socket Nakama can post to.
    NoSocket,
    /// The message is empty.
    Empty,
    /// The message is longer than the composer's cap (20,000 characters).
    TooLong,
    /// The socket the session reported is not its own.
    WrongSession,
    /// The session's inbox socket is gone.
    SocketMissing,
    /// The path the session reported is not a socket of this user's.
    NotASocket,
    /// The session's inbox is not accepting messages.
    NotAccepting,
    /// The session did not take the message in time; it may still arrive.
    TimedOut,
    /// Posting failed before anything was written; `message` says why, for the log.
    Failed {
        /// What went wrong.
        message: String,
    },
    /// Writing the message failed after connecting: the session may have taken it. `message`
    /// says why, for the log.
    WriteFailed {
        /// What went wrong.
        message: String,
    },
}

impl From<MessageError> for MessagingError {
    fn from(error: MessageError) -> Self {
        match error.kind() {
            MessageErrorKind::NoSocket => Self::NoSocket,
            MessageErrorKind::Empty => Self::Empty,
            MessageErrorKind::TooLong => Self::TooLong,
            MessageErrorKind::WrongSession => Self::WrongSession,
            MessageErrorKind::SocketMissing => Self::SocketMissing,
            MessageErrorKind::NotASocket => Self::NotASocket,
            MessageErrorKind::NotAccepting => Self::NotAccepting,
            MessageErrorKind::TimedOut => Self::TimedOut,
            MessageErrorKind::Write => Self::WriteFailed {
                message: error.to_string(),
            },
            _ => Self::Failed {
                message: error.to_string(),
            },
        }
    }
}

/// The agent PID to post to when `inbox`'s session can take messages: a Claude Code session
/// whose process runs.
fn target(inbox: &Inbox) -> Result<u32, MessagingError> {
    if inbox.summary.key.source != Source::ClaudeCode {
        return Err(MessagingError::NotClaudeCode);
    }
    let running = inbox
        .summary
        .process
        .is_some_and(|process| process.liveness == ProcessLiveness::Running);
    match inbox.pid {
        Some(pid) if running => Ok(pid),
        _ => Err(MessagingError::NotLive),
    }
}

async fn inbox(reader: &SessionReader, key: SessionKey) -> Result<Inbox, MessagingError> {
    reader
        .inbox(key)
        .await
        .map_err(|_| MessagingError::Unavailable)?
        .ok_or(MessagingError::NoSession)
}

/// Whether session `key` can be messaged now: resolves when the composer can be offered, and
/// rejects with the `MessagingError` that makes messaging unavailable. Posts nothing.
#[tauri::command]
#[specta::specta]
pub async fn messaging_status(
    reader: State<'_, SessionReader>,
    key: SessionKey,
) -> Result<(), MessagingError> {
    let inbox = inbox(&reader, key).await?;
    let pid = target(&inbox)?;
    Ok(message::check(inbox.socket.as_deref(), Some(pid))?)
}

/// Sends `text` to session `key` as a message from another session. Resolves with the message
/// once the session's inbox took it, within two seconds; rejects with a `MessagingError`.
#[tauri::command]
#[specta::specta]
pub async fn send_message(
    reader: State<'_, SessionReader>,
    messages: State<'_, Messages>,
    key: SessionKey,
    text: String,
) -> Result<SentMessage, MessagingError> {
    let session_id = key.id.clone();
    let inbox = inbox(&reader, key).await?;
    let pid = target(&inbox)?;
    let sent = messages
        .outbox
        .send(&session_id, inbox.socket.as_deref(), Some(pid), &text)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "could not post a message to the session");
            MessagingError::from(error)
        })?;
    Ok(sent.into())
}

/// The messages Nakama sent to session `key`, oldest first, so a composer opened again follows
/// them. Records live in memory: none from before Nakama started.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state and arguments by value"
)]
pub fn sent_messages(messages: State<'_, Messages>, key: SessionKey) -> Vec<SentMessage> {
    messages
        .outbox
        .sent_to(&key.id)
        .into_iter()
        .map(SentMessage::from)
        .collect()
}

#[cfg(test)]
mod tests;
