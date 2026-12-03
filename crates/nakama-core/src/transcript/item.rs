//! Conversation items: what the view renders, independent of where they came from (PRD 08
//! FR-8a).
//!
//! The transcript parser ([`super::Parser`]) is one producer of these items; nothing here names a
//! transcript line type, so another source (an owned session's live stream) can produce the same
//! items later. Every item and field is serialized for the UI in `snake_case`, with the item's
//! kind under `kind`.

use std::collections::BTreeMap;

use nakama_schema::{Plan, PlanChange};
use serde::Serialize;
use serde_json::Value;

/// One entry of the conversation, in the order it was written.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// Stable id: the same item keeps it when an update replaces it
    /// ([`super::Changes::updated`]).
    pub id: String,
    /// When it was written, in milliseconds since the Unix epoch, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    /// What it is.
    #[serde(flatten)]
    pub body: ItemBody,
}

/// What an [`Item`] is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemBody {
    /// A turn the user started, or a message Nakama may have sent ([`PromptAuthor::Inbox`]).
    Prompt(Prompt),
    /// A message another session sent with its address attached: "Message from another session".
    PeerMessage(PeerMessage),
    /// A background sub-agent or command finished: shown collapsed, not as a user prompt.
    TaskResult(TaskResult),
    /// Claude's reply text. Markdown, kept as text: rendering is the view's (ADR 0003).
    Text(AssistantText),
    /// Claude's thinking: shown collapsed.
    Thinking(AssistantText),
    /// A tool call, with its result once it has one.
    ToolCall(ToolCall),
    /// An `AskUserQuestion` call: the questions and what became of them.
    Question(Question),
    /// A change to the agent's plan (Desktop's `update_plan`), with the plan after it.
    PlanUpdate(PlanUpdate),
    /// The turn's recap (Desktop's `wrap_up`): the turn's last text, not a tool call.
    Recap(Recap),
    /// The user interrupted the turn.
    Interrupt,
    /// The conversation was compacted: a divider, with the summary collapsed under it.
    Compaction(Compaction),
    /// A slash command typed in the session, and what it printed.
    SlashCommand(SlashCommand),
    /// A shell command the user ran directly in the session (the terminal's `!` mode).
    ShellCommand(ShellCommand),
    /// A notice the agent showed in the session.
    Notice(Notice),
}

/// A prompt: the text that started or joined a turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prompt {
    /// The text as written, without any wrapper the agent added.
    pub text: String,
    /// Images attached to it, which are not carried.
    #[serde(skip_serializing_if = "is_zero")]
    pub images: u32,
    /// Who wrote it.
    pub author: PromptAuthor,
    /// It arrived while a turn was running and joined that turn instead of starting one.
    #[serde(skip_serializing_if = "is_false")]
    pub mid_turn: bool,
}

/// Who wrote a [`Prompt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PromptAuthor {
    /// The user, in the session.
    Human,
    /// Posted to the session's inbox socket as raw text: how Nakama sends (RPL-3). Shown as the
    /// user's own message marked "Sent from Nakama" when [`InboxPrompt::sent_from_nakama`],
    /// otherwise as a message from another session without a sender.
    Inbox(InboxPrompt),
    /// The agent that launched this sub-agent: the first prompt of a sub-agent's transcript.
    ParentAgent,
    /// An author this version does not know, by the agent's own name for it.
    Other {
        /// The agent's name for the author.
        name: String,
    },
}

/// What is known about a prompt that arrived through the inbox, for matching it to a message
/// Nakama sent (RPL-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InboxPrompt {
    /// When the agent received it, in milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at_ms: Option<i64>,
    /// Whether [`super::SentMessages`] recognised it as one Nakama sent.
    pub sent_from_nakama: bool,
}

/// A message from another session that came with its address ("Message from another session").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeerMessage {
    /// The message as the other session wrote it, without the agent's wrapper.
    pub text: String,
    /// The sending session's name, when it gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Where replies go, as the agent names it (`uds:…`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_address: Option<String>,
    /// The sender's mode, as the agent names it (`prompting`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender_mode: Option<String>,
    /// When the agent received it, in milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at_ms: Option<i64>,
    /// It arrived while a turn was running and joined that turn.
    #[serde(skip_serializing_if = "is_false")]
    pub mid_turn: bool,
}

/// What a finished background task was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    /// A sub-agent the session launched.
    Subagent,
    /// A shell command run in the background.
    Command,
    /// No launching call was found: "Background task".
    Unknown,
}

/// A background sub-agent or command finished, and its result came back as a new turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskResult {
    /// The task's id: the sub-agent's id, or the command's background task id.
    pub task_id: String,
    /// The call that launched it, when the notification names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    /// What it was, from the launching call.
    pub task: TaskKind,
    /// The launching call's description, to name the result by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `completed`, or another status the agent reports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The agent's one-line summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The sub-agent's answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// What the sub-agent used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<TaskUsage>,
}

/// What a finished sub-agent used, as its notification reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TaskUsage {
    /// Tokens the sub-agent used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// Tool calls it made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_uses: Option<u64>,
    /// How long it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// Which model response an assistant item came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Response {
    /// The response's id. One response is written as several items; its usage is counted once
    /// ([`ResponseUsage`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// The model that wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Claude's text or thinking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssistantText {
    /// The text: markdown for a reply.
    pub text: String,
    /// The response it is part of.
    pub response: Response,
}

/// Where a tool call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    /// No result yet.
    Running,
    /// It ran and succeeded.
    Succeeded,
    /// It ran, or tried to, and failed (`is_error`).
    Failed,
    /// It was not allowed to run ([`Decision`] says by whom).
    Denied,
}

/// Who let a tool call run or stopped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecidedBy {
    /// A rule, the permission mode, or a read-only command.
    Config,
    /// The user, in the session.
    User,
    /// A `PermissionRequest` hook: Nakama, when Nakama held the request.
    Hook,
    /// A source this version does not know.
    Other,
}

/// Who decided a tool call, and what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Decision {
    /// Whether the call was allowed.
    pub allowed: bool,
    /// Who decided.
    pub by: DecidedBy,
}

/// A sub-agent a tool call launched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubagentLaunch {
    /// The sub-agent's id, which names its own transcript ([`super::subagent_transcript`]).
    pub agent_id: String,
    /// Whether it runs in the background: its result comes back later as a
    /// [`ItemBody::TaskResult`].
    pub background: bool,
}

/// A tool call and its result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolCall {
    /// The call's id, which its result and any task notification name.
    pub tool_use_id: String,
    /// The tool's name.
    pub name: String,
    /// The tool's input, as the agent wrote it, with every string cut to [`MAX_INPUT_CHARS`]:
    /// enough for a command, a path or a pattern, not a whole file being written.
    pub input: Value,
    /// A string in [`Self::input`] was longer than [`MAX_INPUT_CHARS`].
    #[serde(skip_serializing_if = "is_false")]
    pub input_truncated: bool,
    /// The response it is part of.
    pub response: Response,
    /// Where it stands.
    pub status: ToolStatus,
    /// The result's text, cut to [`MAX_OUTPUT_CHARS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The result's text was longer than [`MAX_OUTPUT_CHARS`].
    #[serde(skip_serializing_if = "is_false")]
    pub output_truncated: bool,
    /// Who let it run or stopped it, when the result says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    /// From the call to its result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The sub-agent it launched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentLaunch>,
    /// The id of the background command it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_task_id: Option<String>,
}

/// The most characters of a tool's output an item carries.
pub const MAX_OUTPUT_CHARS: usize = 100_000;

/// The most characters of each string in a tool's input an item carries.
pub const MAX_INPUT_CHARS: usize = 4_096;

/// One question of an `AskUserQuestion` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AskedQuestion {
    /// The question.
    pub question: String,
    /// Its short header.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// Whether several options may be picked.
    pub multi_select: bool,
    /// The options' labels, in order.
    pub options: Vec<String>,
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    /// The question it answers.
    pub question: String,
    /// The answer as the agent records it; `None` when the user skipped the question (Desktop's
    /// "Skipped", written `"[No preference]"`).
    pub answer: Option<String>,
}

/// What became of an `AskUserQuestion` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum QuestionOutcome {
    /// Waiting for the user.
    Pending,
    /// The user answered at least one question.
    Answered {
        /// One answer per question answered or skipped.
        answers: Vec<Answer>,
    },
    /// The user skipped every question (Desktop).
    Skipped,
    /// The user dismissed it (the terminal's Esc), or it failed.
    Declined,
}

/// An `AskUserQuestion` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    /// The call's id.
    pub tool_use_id: String,
    /// What was asked.
    pub questions: Vec<AskedQuestion>,
    /// What became of it.
    pub outcome: QuestionOutcome,
    /// The response it is part of.
    pub response: Response,
}

/// What an `update_plan` call did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlanEdit {
    /// It set the whole plan.
    Replace,
    /// It moved progress.
    Progress(PlanChange),
}

/// A change to the agent's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanUpdate {
    /// The call's id.
    pub tool_use_id: String,
    /// What it changed.
    pub edit: PlanEdit,
    /// The plan after the change.
    pub plan: Plan,
    /// The response it is part of.
    pub response: Response,
}

/// A turn's recap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recap {
    /// The call's id.
    pub tool_use_id: String,
    /// The recap.
    pub recap: String,
    /// The question left to the user, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// The response it is part of.
    pub response: Response,
}

/// A compaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Compaction {
    /// `manual` or `auto`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// Context tokens before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_tokens: Option<u64>,
    /// Context tokens after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_tokens: Option<u64>,
    /// The summary the conversation continues from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// A slash command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SlashCommand {
    /// The command, with its slash (`/compact`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    /// What it printed, without terminal colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// A shell command run directly in the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellCommand {
    /// The command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// What it printed, cut to [`MAX_OUTPUT_CHARS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What it printed to standard error, cut to [`MAX_OUTPUT_CHARS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A notice shown in the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    /// The notice's level, as the agent names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// The notice.
    pub text: String,
}

/// One model response's usage, counted once however many items it was written as (USG-5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResponseUsage {
    /// The response's id.
    pub message_id: String,
    /// The model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// When the response's first item was written, in milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    /// Its usage.
    pub usage: Usage,
}

/// A response's token usage, as the agent reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Input tokens not read from or written to the cache.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Input tokens written to the cache.
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the cache.
    pub cache_read_input_tokens: u64,
    /// Of the cache writes, those kept 5 minutes.
    pub cache_creation_5m_tokens: u64,
    /// Of the cache writes, those kept 1 hour.
    pub cache_creation_1h_tokens: u64,
    /// Of the output, thinking tokens.
    pub thinking_tokens: u64,
    /// Web searches the server ran.
    pub web_search_requests: u64,
    /// Web fetches the server ran.
    pub web_fetch_requests: u64,
    /// The service tier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    /// The speed setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// A prompt waiting behind a busy turn or an open question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueuedPrompt {
    /// Its text, as queued.
    pub text: String,
    /// When it was queued.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
}

/// Facts about the whole conversation rather than one item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ConversationMeta {
    /// The session's name, set by the user or the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A generated title, for when there is no [`Self::title`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_title: Option<String>,
    /// The latest permission mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// Prompts waiting to be delivered, oldest first. A message Nakama sent is here until the
    /// agent takes it (RPL-4).
    pub queued: Vec<QueuedPrompt>,
}

/// What was read, and what was left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ParseStats {
    /// Lines read.
    pub lines: u64,
    /// Lines of a kind the view does not show, by kind.
    pub skipped: BTreeMap<String, u64>,
    /// Lines of a kind this version does not know, by kind.
    pub unknown: BTreeMap<String, u64>,
    /// Lines that were not a JSON object.
    pub malformed: u64,
    /// Lines longer than [`super::MAX_LINE_BYTES`], left unread.
    pub oversized: u64,
}

impl ParseStats {
    /// How many lines were of a kind this version does not know.
    #[must_use]
    pub fn unknown_total(&self) -> u64 {
        self.unknown.values().sum()
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_false(value: &bool) -> bool {
    !value
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_zero(value: &u32) -> bool {
    *value == 0
}
