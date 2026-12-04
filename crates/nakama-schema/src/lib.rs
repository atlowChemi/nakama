//! Types that cross a process boundary in Nakama.
//!
//! Every producer (hook helper, OpenCode plugin, MCP server) and consumer (backend, UI) builds on
//! these types; JSON Schema and TypeScript are generated from them. See
//! `docs/prd/02-schema-and-wire-contract.md`.
//!
//! - [`Batch`] is what a producer sends: one or more [`Message`]s, one batch per line
//!   ([`framing`]).
//! - A batch may carry a [`Request`]: the app then writes exactly one [`Response`] line back on
//!   the same connection ([`request`], [`framing`]).
//! - [`SessionEvent`] is the envelope every session event carries, with its [`EventBody`] nested
//!   under `body` and tagged by `kind`.
//! - [`batch_schema`] is the JSON Schema generated from these types, and [`validate_batch`] checks
//!   raw bytes against it before deserializing; [`response_schema`] describes the response line.
//! - [`limits`] holds the preview lengths and the line cap; nothing else is size-limited.
//! - [`hooks`] says which Claude Code hooks Claude Code waits for, for the installer and the
//!   helper alike.
//! - [`transcript`] holds the conversation view's items, commands and events: what the app's
//!   transcript reader hands its webview. They are not part of the producer contract (no producer
//!   sends them, and [`batch_schema`] leaves them out), and they follow Claude Code's undocumented
//!   transcript format with no compatibility promise.

mod batch;
mod event;
pub mod framing;
pub mod hooks;
pub mod limits;
pub mod request;
mod schema;
pub mod transcript;
mod validate;

pub use batch::{Batch, Message};
pub use event::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, BackgroundSubagent,
    ChildSession, EventBody, EventKind, HELD_MESSAGE, INPUT_DIGEST_HEX, Plan, PlanChange, PlanStep,
    PlanStepStatus, QuestionOrigin, ReportingTool, SessionEnded, SessionEvent, SessionKey,
    SessionStarted, SessionUpdated, Source, SubagentActivity, SubagentState, Timestamp,
    ToolFinished, ToolOutcome, ToolStarted, TurnFailed, TurnFinished, TurnStarted,
};
pub use request::{
    Decision, PermissionDecision, PermissionDecisionRequest, RejectReason, Rejection, Request,
    RequestBody, Response, ResponseBody,
};
/// Rewrites rustdoc links as plain code. For the code generators only; not part of the contract.
#[doc(hidden)]
pub use schema::plain_code;
pub use schema::{batch_schema, response_schema};
pub use validate::{MAX_DISPLAYED_VIOLATIONS, ValidationError, Violation, validate_batch};

/// The schema version producers write into every [`SessionEvent`].
///
/// An integer that increases on every incompatible change. The backend accepts this version and
/// the previous one (PRD 02 FR-10).
pub const SCHEMA_VERSION: u32 = 1;

/// The oldest schema version the backend accepts: the one before [`SCHEMA_VERSION`] (PRD 02
/// FR-10). Version 0 never existed, so while the current version is 1 this is 1 too.
pub const OLDEST_SUPPORTED_SCHEMA_VERSION: u32 = if SCHEMA_VERSION > 1 {
    SCHEMA_VERSION - 1
} else {
    1
};

/// Whether the backend accepts events written with schema `version`: the current one or the one
/// before it.
#[must_use]
pub const fn is_supported_schema_version(version: u32) -> bool {
    version >= OLDEST_SUPPORTED_SCHEMA_VERSION && version <= SCHEMA_VERSION
}
