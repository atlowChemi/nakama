//! What Nakama sent, and recognising it in a transcript (RPL-4, PRD 09 FR-10).
//!
//! The socket answers nothing, so a message Nakama posts is only **Sent** until it shows in the
//! session's transcript. [`Outbox::send`] records each message (its session, text and time)
//! before posting it with [`message::post`], and the [`Outbox`] is the transcript parser's
//! [`SentMessages`]: an inbox prompt is one Nakama sent when a record names its session and text
//! and was made no later than [`MATCH_SKEW`] after the prompt arrived. The conversation then shows
//! it as the user's own message, marked "Sent from Nakama"; any other inbox prompt shows as a
//! message from another session.
//!
//! The parser asks once per prompt, when it reads the line, so the record must exist before the
//! line can: that is why it is made before posting. A post that failed before reaching the
//! session forgets its record; one that timed out or failed while writing keeps it, since the
//! session may have taken the line.
//!
//! Records live in memory only, the last [`CAPACITY`] of them: after a restart, an older message
//! shows as one from another session. Several conversations read at once, and a conversation
//! opened again reads every line again, so matching never consumes a record. The limit: once
//! Nakama sent a text to a session, a later inbox prompt with the same text in that session, from
//! anyone, also shows as Nakama's (another session's messages carry an address and never match).
//!
//! Every quick reply sent as a message (RPL-5) goes through here too, so it is marked the same way.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use super::message::{self, MessageError};
use crate::transcript::{InboxMessage, SentMessages};

/// How many records are kept; older ones are forgotten first.
pub const CAPACITY: usize = 256;

/// How much earlier than its record a prompt may say it arrived, in milliseconds: the session's
/// clock and Nakama's are the same machine's, but the record is taken just before posting.
pub const MATCH_SKEW: i64 = 5_000;

/// One message Nakama sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The record's number, unique for the life of the [`Outbox`].
    pub id: u64,
    /// The session it went to, as its transcript names it (the session key's id).
    pub session_id: String,
    /// The text, as posted.
    pub text: String,
    /// When it was recorded, in milliseconds since the Unix epoch.
    pub at_ms: i64,
}

/// The messages Nakama sent, kept in memory (module docs). Share it between the command that
/// sends and the conversations that read transcripts.
#[derive(Debug, Default)]
pub struct Outbox {
    inner: Mutex<Records>,
}

#[derive(Debug, Default)]
struct Records {
    next: u64,
    sent: VecDeque<Sent>,
}

impl Outbox {
    /// An empty outbox.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn records(&self) -> MutexGuard<'_, Records> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records that `text` is being sent to `session_id` at `at_ms`, and returns the record.
    pub fn record(&self, session_id: &str, text: &str, at_ms: i64) -> Sent {
        let mut records = self.records();
        records.next += 1;
        let sent = Sent {
            id: records.next,
            session_id: session_id.to_owned(),
            text: text.to_owned(),
            at_ms,
        };
        if records.sent.len() == CAPACITY {
            records.sent.pop_front();
        }
        records.sent.push_back(sent.clone());
        sent
    }

    /// Forgets the record `id`: its message never reached the session.
    pub fn forget(&self, id: u64) {
        self.records().sent.retain(|sent| sent.id != id);
    }

    /// Every record kept, oldest first.
    #[must_use]
    pub fn sent(&self) -> Vec<Sent> {
        self.records().sent.iter().cloned().collect()
    }

    /// The records of messages to `session_id`, oldest first.
    #[must_use]
    pub fn sent_to(&self, session_id: &str) -> Vec<Sent> {
        self.records()
            .sent
            .iter()
            .filter(|sent| sent.session_id == session_id)
            .cloned()
            .collect()
    }

    /// Records `text` for session `session_id`, then posts it to the inbox its record holds
    /// ([`message::post`]). Returns the record once the session's inbox took the line.
    ///
    /// # Errors
    ///
    /// Every error of [`message::post`]; nothing is recorded for a blank message.
    pub async fn send(
        &self,
        session_id: &str,
        inbox_socket: Option<&str>,
        agent_pid: Option<u32>,
        text: &str,
    ) -> Result<Sent, MessageError> {
        if text.trim().is_empty() {
            return Err(MessageError::Empty);
        }
        let sent = self.record(session_id, text, now_ms());
        match message::post(inbox_socket, agent_pid, text).await {
            Ok(()) => Ok(sent),
            Err(error) => {
                if !may_have_arrived(&error) {
                    self.forget(sent.id);
                }
                Err(error)
            }
        }
    }
}

/// Whether the session may have taken the line despite `error`: it failed after connecting.
const fn may_have_arrived(error: &MessageError) -> bool {
    matches!(error, MessageError::TimedOut(_) | MessageError::Io(..))
}

/// The time now, in milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

impl SentMessages for Outbox {
    fn sent_by_nakama(&self, message: &InboxMessage<'_>) -> bool {
        let Some(session_id) = message.session_id else {
            return false;
        };
        let arrived = message.sent_at_ms.or(message.written_at_ms);
        let text = message.text.trim();
        self.records().sent.iter().any(|sent| {
            sent.session_id == session_id
                && sent.text.trim() == text
                && arrived.is_none_or(|arrived| arrived >= sent.at_ms - MATCH_SKEW)
        })
    }
}

#[cfg(test)]
mod tests;
