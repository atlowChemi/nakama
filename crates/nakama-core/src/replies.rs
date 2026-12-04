//! Replies to sessions (PRD 09): what Nakama sends back to an agent.
//!
//! - [`message`]: free-text messages to a Claude Code session's inbox socket (RPL-3).
//! - [`outbox`]: what Nakama sent, recorded before posting and recognised in transcripts (RPL-4).
//! - [`permission`]: decisions on permission requests the hook helper holds (RPL-1).

pub mod message;
pub mod outbox;
pub mod permission;
