//! Types that cross a process boundary in Nakama.
//!
//! Every producer (hook helper, OpenCode plugin, MCP server) and consumer (backend, UI) builds on
//! these types; JSON Schema and TypeScript are generated from them. See
//! `docs/prd/02-schema-and-wire-contract.md`.
//!
//! - [`Batch`] is what a producer sends: one or more [`Message`]s, one batch per line
//!   ([`framing`]).
//! - [`SessionEvent`] is the envelope every session event carries, with its [`EventBody`] nested
//!   under `body` and tagged by `kind`.
//! - [`limits`] holds the size limits the generated JSON Schema will enforce.

mod batch;
mod event;
pub mod framing;
pub mod limits;

pub use batch::{Batch, Message};
pub use event::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, EventBody, Plan,
    PlanStep, PlanStepStatus, QuestionOrigin, ReportingTool, SessionEnded, SessionEvent,
    SessionKey, SessionStarted, SessionUpdated, Source, SubagentActivity, SubagentState, Timestamp,
    ToolFinished, ToolOutcome, ToolStarted, TurnFailed, TurnFinished, TurnStarted,
};

/// The schema version producers write into every [`SessionEvent`].
///
/// An integer that increases on every incompatible change. The backend accepts this version and
/// the previous one (PRD 02 FR-10).
pub const SCHEMA_VERSION: u32 = 1;
