//! Session events: the envelope and the ten event kinds (PRD 02 FR-2 and FR-3).
//!
//! Body fields follow the Claude Code hook mapping in PRD 04. No field is rejected for its length
//! (spec question Q30): only the two previews are cut by the producer (see [`crate::limits`]);
//! everything the user may act on travels in full.

use std::time::{SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One thing that happened in an agent session.
///
/// The envelope fields identify the session and order the event; the [`EventBody`] is nested under
/// `body` and tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SessionEvent {
    /// Schema version the producer wrote this event with ([`crate::SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Producer-generated id, unique per event; the backend drops an id it has already stored.
    pub id: String,
    /// When the producer saw the event, in microseconds since the Unix epoch.
    #[serde(rename = "timestamp_us")]
    pub timestamp: Timestamp,
    /// The session this event belongs to.
    pub session: SessionKey,
    /// The tool whose hook produced the event (spec question Q28).
    pub tool: ReportingTool,
    /// PID of the agent process, used for liveness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// The session's working directory: the agent's current directory when the event fired, which
    /// follows the shell (`cd`) during the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The session's project folder: the directory the agent was started in, which does not
    /// follow `cd` (`CLAUDE_PROJECT_DIR` for Claude Code). Home groups sessions by it. Optional:
    /// older producers and agents without one leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    /// The id of the host app's session that runs this agent, such as Claude Desktop's
    /// `local_<uuid>` (`CLAUDE_CODE_HOST_SESSION_ID`). One host session can hold several agent
    /// sessions over its life (`/clear` starts a new one in the same process). The backend links a
    /// session to the session that started it through this id ([`ToolFinished::child_session`]).
    /// Optional: sessions not run by a host app, older producers and other agents leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_session_id: Option<String>,
    /// The host app's title for the session (`CLAUDE_CODE_SESSION_NAME`), such as the title Claude
    /// Desktop generated, as it stood when the agent process started. Cut by the producer to
    /// [`crate::limits::HOST_TITLE_CHARS`]. Optional, like `host_session_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_title: Option<String>,
    /// The session that started this one, such as the dispatcher of a background job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<SessionKey>,
    /// Path of the session's inbox socket (`CLAUDE_CODE_MESSAGING_SOCKET`), for replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox_socket: Option<String>,
    /// What happened.
    pub body: EventBody,
}

/// A point in time with microsecond precision: microseconds since the Unix epoch.
///
/// Microseconds order events that fire within the same millisecond (spec question Q3); ties are
/// broken by kind in the reducer.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(transparent)]
// TypeScript sees a `number`, not a `bigint` (specta refuses `u64` by default): `JSON.parse` yields
// a number, and microseconds since the epoch stay below 2^53, exact in a double, until the year
// 2255. `u32` is only the stand-in specta renders as a plain `number`; `f64` would add `| null`.
pub struct Timestamp(#[cfg_attr(feature = "specta", specta(type = u32))] u64);

impl Timestamp {
    /// A timestamp from microseconds since the Unix epoch.
    #[must_use]
    pub const fn from_micros(micros: u64) -> Self {
        Self(micros)
    }

    /// Microseconds since the Unix epoch.
    #[must_use]
    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// The current time. A clock before the Unix epoch reads as the epoch.
    #[must_use]
    pub fn now() -> Self {
        let micros = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_micros());
        Self(u64::try_from(micros).unwrap_or(u64::MAX))
    }
}

/// Identifies a session: the source and the source's own session id (`claude-code:<session_id>`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SessionKey {
    /// The integration the session reports through.
    pub source: Source,
    /// The session id the source assigned.
    pub id: String,
}

/// The integration a session reports through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Claude Code hooks, in the CLI, IDEs or Claude Desktop, and any tool that imports them.
    ClaudeCode,
    /// The OpenCode plugin (PRD 11).
    #[serde(rename = "opencode")]
    OpenCode,
}

/// The tool whose hook produced an event (PRD 04 FR-12 and FR-13, spec question Q28).
///
/// Every process that runs the hook is reported; this says what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReportingTool {
    /// Claude Code itself.
    ClaudeCode,
    /// A Claude Code background job or daemon worker (`CLAUDE_JOB_DIR` set). Its dispatching
    /// session, when known, is the event's `parent_session`.
    ClaudeCodeBackgroundJob,
    /// Another agent, recognized by its environment markers and reported under its own name
    /// (for example a CLI that imports Claude Code's hooks, or OpenCode).
    OtherAgent {
        /// The agent's name.
        name: String,
    },
    /// A process that ran the hook but was not recognized. Never reported as Claude Code.
    Unknown {
        /// The process name, when it could be read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        process_name: Option<String>,
    },
}

/// What happened in a session, tagged by `kind` and nested under the envelope's `body`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind")]
pub enum EventBody {
    /// The session started or resumed (`SessionStart`).
    #[serde(rename = "session.started")]
    SessionStarted(SessionStarted),
    /// Session-level facts changed: title, plan, sub-agents, mode.
    #[serde(rename = "session.updated")]
    SessionUpdated(SessionUpdated),
    /// The session ended (`SessionEnd`).
    #[serde(rename = "session.ended")]
    SessionEnded(SessionEnded),
    /// The user submitted a prompt (`UserPromptSubmit`).
    #[serde(rename = "turn.started")]
    TurnStarted(TurnStarted),
    /// The agent is about to run a tool (`PreToolUse`).
    #[serde(rename = "tool.started")]
    ToolStarted(ToolStarted),
    /// A tool call finished (`PostToolUse`, `PostToolUseFailure`).
    #[serde(rename = "tool.finished")]
    ToolFinished(ToolFinished),
    /// The session is blocked on the user: a permission or a question.
    #[serde(rename = "attention.requested")]
    AttentionRequested(AttentionRequested),
    /// A permission or question was settled.
    #[serde(rename = "attention.resolved")]
    AttentionResolved(AttentionResolved),
    /// The turn ended (`Stop`). A compaction never ends one (HKH-P1b).
    #[serde(rename = "turn.finished")]
    TurnFinished(TurnFinished),
    /// The turn ended with an error (`StopFailure`).
    #[serde(rename = "turn.failed")]
    TurnFailed(TurnFailed),
}

impl EventBody {
    /// The `kind` tag this body is serialized with, such as `"turn.started"`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        self.event_kind().as_str()
    }

    /// The body's kind, without its fields.
    #[must_use]
    pub const fn event_kind(&self) -> EventKind {
        match self {
            Self::SessionStarted(_) => EventKind::SessionStarted,
            Self::SessionUpdated(_) => EventKind::SessionUpdated,
            Self::SessionEnded(_) => EventKind::SessionEnded,
            Self::TurnStarted(_) => EventKind::TurnStarted,
            Self::ToolStarted(_) => EventKind::ToolStarted,
            Self::ToolFinished(_) => EventKind::ToolFinished,
            Self::AttentionRequested(_) => EventKind::AttentionRequested,
            Self::AttentionResolved(_) => EventKind::AttentionResolved,
            Self::TurnFinished(_) => EventKind::TurnFinished,
            Self::TurnFailed(_) => EventKind::TurnFailed,
        }
    }
}

/// The kind of an event, named as its body's `kind` tag. Not part of a batch: the store and the
/// app use it to say what a session last did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum EventKind {
    /// `session.started`.
    #[serde(rename = "session.started")]
    SessionStarted,
    /// `session.updated`.
    #[serde(rename = "session.updated")]
    SessionUpdated,
    /// `session.ended`.
    #[serde(rename = "session.ended")]
    SessionEnded,
    /// `turn.started`.
    #[serde(rename = "turn.started")]
    TurnStarted,
    /// `tool.started`.
    #[serde(rename = "tool.started")]
    ToolStarted,
    /// `tool.finished`.
    #[serde(rename = "tool.finished")]
    ToolFinished,
    /// `attention.requested`.
    #[serde(rename = "attention.requested")]
    AttentionRequested,
    /// `attention.resolved`.
    #[serde(rename = "attention.resolved")]
    AttentionResolved,
    /// `turn.finished`.
    #[serde(rename = "turn.finished")]
    TurnFinished,
    /// `turn.failed`.
    #[serde(rename = "turn.failed")]
    TurnFailed,
}

impl EventKind {
    /// The kind as written in a body's `kind` tag, such as `"turn.started"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SessionStarted => "session.started",
            Self::SessionUpdated => "session.updated",
            Self::SessionEnded => "session.ended",
            Self::TurnStarted => "turn.started",
            Self::ToolStarted => "tool.started",
            Self::ToolFinished => "tool.finished",
            Self::AttentionRequested => "attention.requested",
            Self::AttentionResolved => "attention.resolved",
            Self::TurnFinished => "turn.finished",
            Self::TurnFailed => "turn.failed",
        }
    }
}

/// Body of `session.started`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SessionStarted {
    /// The session's title, if one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Why the session started, as the agent names it (Claude Code: `startup`, `resume` or
    /// `clear`). The backend uses it to tell a session started anew in a host session (`clear`)
    /// from one nested inside another session's process, which inherits its host session id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Path of the session's transcript file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    /// The agent's permission mode, as the agent names it (for example `default` or `plan`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// The agent's reasoning effort, as the agent names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// Body of `session.updated`. Only the facts that changed are present.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SessionUpdated {
    /// The session's new title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Path of the session's transcript file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    /// The agent's permission mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// The agent's reasoning effort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The agent's current plan, replacing any earlier one (PRD 04 FR-9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// A change to the current plan's progress, applied to the newest `plan` before it (Claude
    /// Desktop's `update_plan` with `advance`, `done` or `start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_change: Option<PlanChange>,
    /// A sub-agent started or stopped (`SubagentStart`, `SubagentStop`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentActivity>,
}

/// An agent's plan: its steps in order, each with a status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Plan {
    /// The steps, in order.
    pub steps: Vec<PlanStep>,
}

impl Plan {
    /// Progress as (completed steps, total steps), for "step 2 of 4".
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        let completed = self
            .steps
            .iter()
            .filter(|step| step.status == PlanStepStatus::Completed)
            .count();
        (completed, self.steps.len())
    }
}

/// A change to a [`Plan`]'s progress that names steps by position, applied in this order: the
/// `done` steps are completed, then `advance`, then `start`. A position past the plan's end is
/// ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PlanChange {
    /// Completes the first step in progress and starts the next pending one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub advance: bool,
    /// Steps to complete, by 1-based position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<u32>,
    /// A step to start, by 1-based position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
}

impl PlanChange {
    /// `plan` with this change applied.
    #[must_use]
    pub fn apply(&self, mut plan: Plan) -> Plan {
        for &position in &self.done {
            if let Some(step) = usize::try_from(position)
                .ok()
                .and_then(|position| position.checked_sub(1))
                .and_then(|index| plan.steps.get_mut(index))
            {
                step.status = PlanStepStatus::Completed;
            }
        }
        if self.advance {
            let steps = &mut plan.steps;
            let current = steps
                .iter()
                .position(|step| step.status == PlanStepStatus::InProgress);
            if let Some(current) = current {
                steps[current].status = PlanStepStatus::Completed;
            }
            let from = current.map_or(0, |current| current + 1);
            if let Some(next) = steps
                .iter()
                .enumerate()
                .skip(from)
                .chain(steps.iter().enumerate().take(from))
                .find(|(_, step)| step.status == PlanStepStatus::Pending)
                .map(|(index, _)| index)
            {
                steps[next].status = PlanStepStatus::InProgress;
            }
        }
        if let Some(start) = self.start
            && let Some(step) = usize::try_from(start)
                .ok()
                .and_then(|position| position.checked_sub(1))
                .and_then(|index| plan.steps.get_mut(index))
        {
            step.status = PlanStepStatus::InProgress;
        }
        plan
    }
}

/// One step of a [`Plan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PlanStep {
    /// What the step does.
    pub content: String,
    /// Where the step stands.
    pub status: PlanStepStatus,
}

/// Where a [`PlanStep`] stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    /// Not started.
    Pending,
    /// Being worked on.
    InProgress,
    /// Done.
    Completed,
}

/// A sub-agent starting or stopping inside a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SubagentActivity {
    /// The sub-agent's id.
    pub agent_id: String,
    /// The sub-agent's type, as the agent names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// Whether it started or stopped.
    pub state: SubagentState,
}

/// Whether a sub-agent started or stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum SubagentState {
    /// The sub-agent started.
    Started,
    /// The sub-agent stopped.
    Stopped,
}

/// Body of `session.ended`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SessionEnded {
    /// Why the session ended, as the agent names it (for example `logout` or `clear`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Body of `turn.started`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TurnStarted {
    /// The agent's id for this prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// The start of the prompt, cut by the producer to
    /// [`crate::limits::PROMPT_PREVIEW_CHARS`]. The full prompt is in the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_preview: Option<String>,
    /// The session's title (`session_title`), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The agent's permission mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// The agent's reasoning effort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The prompt is the agent's own report that background work finished (Claude Code's
    /// `<task-notification>`), not the user's: it starts a turn, but answers no question that
    /// ended the previous one (spec question Q48).
    #[serde(default, skip_serializing_if = "is_false")]
    pub task_notification: bool,
}

/// Body of `tool.started`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolStarted {
    /// The agent's id for this tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// The tool's name, such as `Bash`.
    pub tool_name: String,
    /// A one-line summary of the call (the first line of a command, a file path), in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The agent's id for the prompt the call belongs to ([`TurnStarted::prompt_id`]). With
    /// `agent_id`, the tool name and `input_digest`, it ties a permission prompt that cannot name
    /// its call to it ([`AttentionRequested`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// The sub-agent that made the call; absent for the session's main agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// A digest of the call's input exactly as the agent sent it ([`INPUT_DIGEST_HEX`] hex
    /// digits). Never the input itself: it only tells whether two hooks describe the same call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_digest: Option<String>,
    /// The absolute folders the call works in, as its input names them (spec question Q83): the
    /// folder of a file it reads or edits, the folder it searches, a folder a `cd` at the start of
    /// a shell command moves to. In the order the input names them, each once, at most
    /// [`crate::limits::TOOL_FOLDERS`]. Never a file's contents, and nothing expanded or guessed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
}

/// How many lowercase hex digits an input digest has ([`ToolStarted::input_digest`]): the first
/// 16 bytes of the SHA-256 of the input's JSON text.
pub const INPUT_DIGEST_HEX: usize = 32;

/// Body of `tool.finished`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolFinished {
    /// The agent's id for this tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// The tool's name.
    pub tool_name: String,
    /// Whether the call succeeded. Tool output is never forwarded.
    pub outcome: ToolOutcome,
    /// The host app session this call started, when the call was the host's own tool for starting
    /// one (Claude Desktop's `start_session` or `hand_off_to_session`) and it succeeded. Only the
    /// new session's id and title are taken from the call; nothing else of its input or output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_session: Option<ChildSession>,
    /// The sub-agent that made the call; absent for the session's main agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The sub-agent this call started in the background (Claude Code's `Agent` call answering
    /// `status: "async_launched"`), which outlives the call and the turn (spec question Q48).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_agent: Option<String>,
}

/// A host app session that another session started ([`ToolFinished::child_session`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ChildSession {
    /// The new session's host session id: the `host_session_id` its own events will carry.
    pub host_session_id: String,
    /// The title it was started with, cut by the producer to
    /// [`crate::limits::HOST_TITLE_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// How a tool call ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcome {
    /// `PostToolUse`.
    #[default]
    Succeeded,
    /// `PostToolUseFailure`.
    Failed,
}

/// Body of `attention.requested`.
///
/// The backend keeps one attention per tool call (spec question Q4). A hook that cannot name its
/// call (Claude Code's `PermissionRequest`) sends the call's `prompt_id`, `agent_id` and
/// `input_digest` instead, and the backend ties it to the `tool.started` with the same values,
/// whichever of the two arrives first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AttentionRequested {
    /// The tool call this attention belongs to, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// What the session is waiting for.
    pub request: AttentionRequest,
    /// The agent's id for the prompt the wait belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// The sub-agent that is waiting; absent for the session's main agent. A sub-agent's wait
    /// outlives the main agent's turn: only its own call's events, or the sub-agent stopping,
    /// close it (spec question Q48).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The digest of the call's input ([`ToolStarted::input_digest`]), when `tool_use_id` is
    /// unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_digest: Option<String>,
    /// The MCP server whose dialog is waiting ([`QuestionOrigin::McpElicitation`]). Its
    /// `attention.resolved` names the same server and prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_server: Option<String>,
    /// A reminder that a wait is still open (Claude Code's `Notification` `permission_prompt`,
    /// 6 s later), which names no call: it belongs to the newest wait of the same prompt, and
    /// opens one only when there is none.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reminder: bool,
}

impl AttentionRequested {
    /// A request for `request` with nothing else known.
    #[must_use]
    pub const fn new(request: AttentionRequest) -> Self {
        Self {
            tool_use_id: None,
            request,
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }
    }
}

/// Whether `value` is `false`, so a flag that is off is left out of the JSON.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// What a session is waiting for, tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AttentionRequest {
    /// The agent wants permission to run a tool (`PermissionRequest`, `Notification`
    /// `permission_prompt`).
    Permission {
        /// The tool asking for permission.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_name: Option<String>,
        /// A one-line summary of the call, in full.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// The agent's own message about the prompt, in full.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The agent asked the user a question.
    Question {
        /// Where the question came from.
        origin: QuestionOrigin,
        /// The question, in full.
        question: String,
        /// Every option offered, with its description, in full. Always sent, possibly empty;
        /// optional on input only, where a missing list reads as empty.
        #[serde(default)]
        options: Vec<AttentionOption>,
        /// Whether more than one option may be chosen. Always sent; optional on input only, where
        /// a missing value reads as `false`.
        #[serde(default)]
        multi_select: bool,
    },
    /// A message from another session waits for the user's approval in the session (spec
    /// question Q86, PRD 09 FR-16). A terminal session that holds a peer message fires
    /// `Notification` (`permission_prompt`) with exactly the message [`HELD_MESSAGE`] and no
    /// `PermissionRequest`. Nothing in Nakama can approve it: it is answered in the session. It
    /// is a wait of its own, never joined to a permission wait, and closes on the session's next
    /// event.
    HeldMessage {
        /// Claude Code's message, in full.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

/// The `message` of Claude Code's `Notification` (`permission_prompt`) for a peer message held
/// for approval ([`AttentionRequest::HeldMessage`], RPL-P2). Matched exactly: any other text is a
/// permission reminder.
pub const HELD_MESSAGE: &str = "A message from another session needs your approval";

/// Where a question came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum QuestionOrigin {
    /// The agent's question tool (`AskUserQuestion`), asked mid-turn.
    AskUserQuestion,
    /// A question that ends the turn, such as Claude Desktop's (PRD 04 FR-8): the following
    /// `turn.finished` leaves the session waiting on the user.
    EndOfTurn,
    /// An MCP server's dialog (`Elicitation`).
    McpElicitation,
}

/// One option offered with a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AttentionOption {
    /// The option's label, as shown on a quick-reply button.
    pub label: String,
    /// A longer description, if the agent gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Body of `attention.resolved`.
///
/// It settles the attention of its tool call, or else the dialog of its MCP server in its prompt;
/// with neither, every open attention.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AttentionResolved {
    /// The tool call whose attention was settled, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// The agent's id for the prompt the settled wait belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// The MCP server whose dialog was settled (`ElicitationResult`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_server: Option<String>,
    /// Nakama's own resolution of a permission prompt that got no reminder (`Notification`
    /// `permission_prompt`) within its grace period after the request, so the user answered it
    /// (HKH-9). No hook sends it. It settles its call's permission only while no reminder joined
    /// that wait, so a reminder that arrives after it keeps the wait open.
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_reminder: bool,
}

/// Body of `turn.finished`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TurnFinished {
    /// The start of the agent's last message (`last_assistant_message`), cut by the producer to
    /// [`crate::limits::LAST_MESSAGE_PREVIEW_CHARS`]. The full message is in the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_preview: Option<String>,
    /// The sub-agents still running in the background when the turn ended (Claude Code's
    /// `background_tasks` of type `subagent`), each listed once. Empty when none were running;
    /// absent when the agent did not say, so nothing can be told from it. A sub-agent started
    /// before the turn ended and not listed has stopped (spec question Q48).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_subagents: Option<Vec<BackgroundSubagent>>,
}

/// A sub-agent running in the background when a turn ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct BackgroundSubagent {
    /// The sub-agent's id, as `SubagentStart` and `SubagentStop` name it.
    pub agent_id: String,
    /// The sub-agent's type, as the agent names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
}

/// Body of `turn.failed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TurnFailed {
    /// The error, as the agent reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(statuses: &[PlanStepStatus]) -> Plan {
        Plan {
            steps: statuses
                .iter()
                .enumerate()
                .map(|(index, status)| PlanStep {
                    content: format!("step {index}"),
                    status: *status,
                })
                .collect(),
        }
    }

    fn statuses(plan: &Plan) -> Vec<PlanStepStatus> {
        plan.steps.iter().map(|step| step.status).collect()
    }

    #[test]
    fn plan_changes_move_progress_by_position() {
        use PlanStepStatus::{Completed as C, InProgress as I, Pending as P};
        let advance = PlanChange {
            advance: true,
            ..PlanChange::default()
        };
        assert_eq!(statuses(&advance.apply(plan(&[I, P, P]))), [C, I, P]);
        assert_eq!(statuses(&advance.apply(plan(&[C, C, I]))), [C, C, C]);
        assert_eq!(statuses(&advance.apply(plan(&[P, P]))), [I, P]);
        // Out of order: the next pending step after the current one, else the first.
        assert_eq!(statuses(&advance.apply(plan(&[P, I, C]))), [I, C, C]);

        let out_of_order = PlanChange {
            done: vec![2, 9, 0],
            start: Some(4),
            ..PlanChange::default()
        };
        assert_eq!(
            statuses(&out_of_order.apply(plan(&[I, P, P, P]))),
            [I, C, P, I]
        );
        assert_eq!(
            statuses(&PlanChange::default().apply(plan(&[I, P]))),
            [I, P]
        );
    }
}
