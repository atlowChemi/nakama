//! Batches: what a producer sends in one line (PRD 02 FR-1).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::event::SessionEvent;

/// One or more messages a producer sends together, framed as one line ([`crate::framing`]).
///
/// There is no cap on the number of messages; only the framed line as a whole is capped, for
/// memory protection ([`crate::limits::MAX_LINE_BYTES`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Batch {
    /// The messages, in the order the producer saw them.
    pub messages: Vec<Message>,
}

impl Batch {
    /// A batch of the given messages.
    #[must_use]
    pub fn new(messages: Vec<Message>) -> Self {
        Self { messages }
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
