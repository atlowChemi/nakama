//! Batches: what a producer sends in one line (PRD 02 FR-1).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::event::SessionEvent;
use crate::request::Request;

/// One or more messages a producer sends together, framed as one line ([`crate::framing`]).
///
/// There is no cap on the number of messages; only the framed line as a whole is capped, for
/// memory protection ([`crate::limits::MAX_LINE_BYTES`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Batch {
    /// The messages, in the order the producer saw them. May be empty when the batch only carries
    /// a request.
    pub messages: Vec<Message>,
    /// A request the app answers with one [`crate::Response`] line on the same connection, once
    /// the messages are stored. Absent for a batch that needs no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<Request>,
}

impl Batch {
    /// A batch of the given messages, with no request.
    #[must_use]
    pub fn new(messages: Vec<Message>) -> Self {
        Self {
            messages,
            request: None,
        }
    }

    /// A batch of the given messages carrying `request`.
    #[must_use]
    pub fn with_request(messages: Vec<Message>, request: Request) -> Self {
        Self {
            messages,
            request: Some(request),
        }
    }
}

impl From<Message> for Batch {
    fn from(message: Message) -> Self {
        Self::new(vec![message])
    }
}

impl From<SessionEvent> for Batch {
    fn from(event: SessionEvent) -> Self {
        Message::from(event).into()
    }
}

/// One message in a [`Batch`], tagged by `type`.
///
/// Usage snapshots (PRD 10) and panel operations (PRD 12) join as further variants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Something happened in an agent session.
    SessionEvent(SessionEvent),
}

impl From<SessionEvent> for Message {
    fn from(event: SessionEvent) -> Self {
        Self::SessionEvent(event)
    }
}
