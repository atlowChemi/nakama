//! Requests and responses: exchanges where the app answers on the same connection (PRD 02 FR-9,
//! spec question Q2).
//!
//! A producer that needs an answer (the hook helper holding a permission request, PRD 09; later
//! the MCP server relaying a tool call, PRD 12) attaches a [`Request`] to the [`crate::Batch`] it
//! sends. The app stores the batch's messages as usual, then writes exactly one [`Response`] line
//! back on the same connection ([`crate::framing`]). A batch without a request gets no line back,
//! as before.
//!
//! The request rides on an ordinary batch, so an app from before requests still stores the
//! batch's events (unknown properties are allowed, PRD 02 FR-6) and simply never answers: the
//! producer then gives up after its own timeout, as it does when the app is busy.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A request attached to a [`crate::Batch`]: the app answers it with one [`Response`] line on the
/// same connection, after the batch's messages are stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Request {
    /// Schema version the request was written with ([`crate::SCHEMA_VERSION`]). The app answers
    /// in the same version.
    pub schema_version: u32,
    /// The producer's id for this request, unique for each request. The response carries it back.
    pub id: String,
    /// How long the producer waits for the response, in milliseconds, counted from when it has
    /// written the request. The app stops working on the request once this has passed (or
    /// [`crate::limits::MAX_REQUEST_WAIT_MS`], if sooner), or once the producer closes the
    /// connection, and then writes nothing.
    pub timeout_ms: u32,
    /// What the producer asks for.
    pub body: RequestBody,
}

/// What a [`Request`] asks for, tagged by `kind`.
///
/// MCP relays (PRD 12) join as a further kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RequestBody {
    /// The user's decision on a permission request (PRD 09 FR-1), answered with
    /// [`ResponseBody::PermissionDecision`].
    PermissionDecision(PermissionDecisionRequest),
}

impl RequestBody {
    /// The `kind` tag of this request.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::PermissionDecision(_) => "permission_decision",
        }
    }
}

/// Body of a `permission_decision` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PermissionDecisionRequest {
    /// The id of the `attention.requested` event, sent in the same batch, whose permission
    /// request this asks about.
    pub event_id: String,
}

/// The app's one answer to a [`Request`], written as one line on the request's connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Response {
    /// Schema version of the response: the request's own ([`Request::schema_version`]).
    pub schema_version: u32,
    /// The id of the request this answers: the request's own [`Request::id`].
    pub id: String,
    /// The answer.
    pub body: ResponseBody,
}

impl Response {
    /// The response to `request` carrying `body`, in the request's schema version.
    #[must_use]
    pub fn to(request: &Request, body: ResponseBody) -> Self {
        Self {
            schema_version: request.schema_version,
            id: request.id.clone(),
            body,
        }
    }
}

/// What a [`Response`] says, tagged by `kind`: the answer of the request's kind, or why the app did
/// not answer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResponseBody {
    /// The answer to a `permission_decision` request.
    PermissionDecision(PermissionDecision),
    /// The app read the request but will not answer it.
    Rejected(Rejection),
}

/// Body of a `permission_decision` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PermissionDecision {
    /// What the user decided.
    pub decision: Decision,
}

/// The user's decision on a permission request (PRD 09 FR-2). Allowing is always for this one
/// call (PRD 09 FR-3).
///
/// A unit decision is a string (`"allow"`); [`Decision::Answer`] and [`Decision::Other`] are
/// objects (`{"answer":{"option":"…"}}`, `{"other":{"text":"…"}}`). A helper that does not know
/// one cannot read the response, and prints its neutral answer, as for no decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Run the tool call.
    Allow,
    /// Do not run the tool call.
    Deny,
    /// No decision from Nakama: the session asks in its own prompt, as if Nakama were not there.
    Undecided,
    /// Answers a held `AskUserQuestion` (spec question Q84) with the option labelled `option`. The
    /// helper allows the call with the answer in its input, and only when `option` is one its
    /// question offers; any other decision on a question is no decision.
    Answer {
        /// The picked option's label, exactly as the question offers it.
        option: String,
    },
    /// Answers a held `AskUserQuestion` with the user's own words instead of an option ("Other",
    /// as Claude Code's own picker offers it). The helper allows the call with `text` as the
    /// answer, as typed; Claude reads it word for word.
    Other {
        /// What the user typed: never blank ([`is_blank`]), at most 20,000 characters.
        text: String,
    },
}

/// Whether `text` is blank: nothing but white space, as JavaScript's `\s` with U+0085 added
/// (Unicode white space and the byte order mark). The webview, the app and the helper all refuse
/// blank words for "Other" ([`Decision::Other`]) by this one rule, so none of them sends what
/// another refuses.
#[must_use]
pub fn is_blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{feff}')
}

/// Body of a `rejected` response: why the app will not answer a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Rejection {
    /// Why, as a code the producer can act on.
    pub reason: RejectReason,
    /// Why, in words, for the producer's log. Cut to [`crate::limits::REJECTION_MESSAGE_CHARS`].
    pub message: String,
}

/// Why the app rejected a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// The line is not a valid batch (not matching the schema, or written with a schema version
    /// the app does not accept), and its messages were not stored; or the producer sent more on
    /// the connection before its answer, which the app then closes.
    Invalid,
    /// The app does not answer this kind of request.
    Unsupported,
    /// The app cannot answer now, such as when its store has stopped.
    Unavailable,
}
