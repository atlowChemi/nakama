//! The hook payload's field allowlist (PRD 04 FR-2, FR-7).
//!
//! The payload is read straight into these structs. Every field not named here (tool output,
//! file contents and diffs, the rest of a prompt, the model, anything a new Claude Code version
//! adds) is skipped while parsing with `serde`'s [`IgnoredAny`](serde::de::IgnoredAny) and never
//! held in memory, unlike a `serde_json::Value`, which costs about 18 times the payload. Fields
//! are read leniently ([`lenient`]): one of an unexpected type reads as absent.
//!
//! Adding a field here is what lets it leave the session, so each one needs a reason.
//!
//! Grok Build runs the hooks in `~/.claude/settings.json` too, with a camelCase payload
//! (`sessionId`, `toolName`, `toolInput`, by its documentation). Those few fields are also read
//! under their camelCase names, into fields of their own, and stand in for the `snake_case` ones
//! only where those are absent ([`HookPayload::with_camel_case`]), so its runs are reported like
//! the others (PRD 04 FR-12). A payload with both forms keeps the `snake_case` one and still maps.

use serde::Deserialize;

use super::desktop::SessionIds;
use super::lenient;

/// The allowlisted fields of a Claude Code hook payload, for every hook Nakama maps.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct HookPayload {
    /// Every hook: the session the event belongs to.
    #[serde(deserialize_with = "lenient::text")]
    pub session_id: Option<String>,
    /// Every hook: the session's working directory.
    #[serde(deserialize_with = "lenient::text")]
    pub cwd: Option<String>,
    /// Every hook: the transcript file, which the conversation view reads in place.
    #[serde(deserialize_with = "lenient::text")]
    pub transcript_path: Option<String>,
    /// Most hooks: the permission mode, as Claude Code names it.
    #[serde(deserialize_with = "lenient::text")]
    pub permission_mode: Option<String>,
    /// The reasoning effort, where Claude Code sends it as text.
    #[serde(deserialize_with = "lenient::text")]
    pub effort: Option<String>,
    /// `SessionStart`: why the session started (`startup`, `resume`, `clear` or `compact`). Read
    /// to tell a compaction from a new session, and forwarded on `session.started` so the backend
    /// can tell a `/clear` in a Desktop session from a nested session that inherited its id.
    #[serde(deserialize_with = "lenient::text")]
    pub source: Option<String>,
    /// `SessionStart` and `UserPromptSubmit`: the session's custom title (`--name`, `/rename`, a
    /// hook's `sessionTitle`). Claude Code leaves it out for a session nobody named, even when it
    /// shows a generated title, so most sessions never send one.
    #[serde(deserialize_with = "lenient::text")]
    pub session_title: Option<String>,
    /// `UserPromptSubmit`: the prompt's id.
    #[serde(deserialize_with = "lenient::text")]
    pub prompt_id: Option<String>,
    /// `UserPromptSubmit`: the prompt, already cut to the preview length while parsing. The full
    /// prompt is never kept.
    #[serde(rename = "prompt", deserialize_with = "lenient::prompt_preview")]
    pub prompt_preview: Option<String>,
    /// Tool hooks: the tool's name.
    #[serde(deserialize_with = "lenient::text")]
    pub tool_name: Option<String>,
    /// Tool hooks: the tool call's id.
    #[serde(deserialize_with = "lenient::text")]
    pub tool_use_id: Option<String>,
    /// Tool hooks: the few input fields a one-line summary is built from.
    #[serde(deserialize_with = "lenient::object")]
    pub tool_input: Option<ToolInput>,
    /// `PostToolUse`: the Desktop session ids in the tool's response, and nothing else of it
    /// ([`SessionIds`]). Used only for Desktop's start tools ([`super::desktop`]), whose response
    /// names the session they started.
    pub tool_response: SessionIds,
    /// `Stop`: the agent's last message, already cut to the preview length while parsing.
    #[serde(
        rename = "last_assistant_message",
        deserialize_with = "lenient::message_preview"
    )]
    pub last_message_preview: Option<String>,
    /// `StopFailure`: the error's type, as Claude Code names it (for example `rate_limit`). Read
    /// for `StopFailure` only; `PostToolUseFailure`'s error text is tool output and never leaves.
    #[serde(deserialize_with = "lenient::first_line")]
    pub error: Option<String>,
    /// `SessionEnd`: why the session ended.
    #[serde(deserialize_with = "lenient::text")]
    pub reason: Option<String>,
    /// Grok Build's `sessionId`: [`Self::session_id`] when that is absent.
    #[serde(rename = "sessionId", deserialize_with = "lenient::text")]
    pub camel_session_id: Option<String>,
    /// Grok Build's `toolName`: [`Self::tool_name`] when that is absent.
    #[serde(rename = "toolName", deserialize_with = "lenient::text")]
    pub camel_tool_name: Option<String>,
    /// Grok Build's `toolInput`: [`Self::tool_input`] when that is absent.
    #[serde(rename = "toolInput", deserialize_with = "lenient::object")]
    pub camel_tool_input: Option<ToolInput>,
}

impl HookPayload {
    /// The payload with each camelCase field moved into its `snake_case` one where that is absent.
    /// The `snake_case` form wins when both are present.
    #[must_use]
    pub fn with_camel_case(mut self) -> Self {
        self.session_id = self.session_id.or(self.camel_session_id.take());
        self.tool_name = self.tool_name.or(self.camel_tool_name.take());
        self.tool_input = self.tool_input.or(self.camel_tool_input.take());
        self
    }
}

/// The input fields tool summaries use ([`super::summary`]), each kept to its first line.
///
/// Everything else in a tool's input (file contents, edit strings, a command's other lines) is
/// skipped.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ToolInput {
    /// `Bash`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub command: Option<String>,
    /// `Read`, `Edit`, `MultiEdit`, `Write`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub file_path: Option<String>,
    /// `NotebookEdit`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub notebook_path: Option<String>,
    /// `LS`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub path: Option<String>,
    /// `Glob`, `Grep`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub pattern: Option<String>,
    /// `WebFetch`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub url: Option<String>,
    /// `WebSearch`.
    #[serde(deserialize_with = "lenient::first_line")]
    pub query: Option<String>,
    /// `Task` and `Agent`: the sub-agent's short task description.
    #[serde(deserialize_with = "lenient::first_line")]
    pub description: Option<String>,
    /// `Skill`: the skill's name.
    #[serde(deserialize_with = "lenient::first_line")]
    pub skill: Option<String>,
    /// Desktop's start tools ([`super::desktop::START_SESSION_TOOLS`]): the new session's title,
    /// read in full to find where Desktop's response echoes it, and cut like a host title before
    /// it is sent. Their prompt and background are never read.
    #[serde(deserialize_with = "lenient::text")]
    pub title: Option<String>,
}
