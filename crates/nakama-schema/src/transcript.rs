//! Conversation items and the conversation stream's commands and events (PRD 08, CNV-1, CNV-3):
//! what the app's transcript reader hands the UI, and what the UI asks of it.
//!
//! These types cross only the boundary between the app's backend and its webview; they are **not**
//! part of the producer wire contract. They are left out of [`crate::batch_schema`] and
//! [`crate::validate_batch`], and no producer sends them. They mirror Claude Code's transcript
//! format, which is undocumented and changes with Claude Code, so they change with it too, with no
//! compatibility promise to anyone outside Nakama. Their TypeScript comes with the app's bindings
//! (`specta` feature), as the other app types' does.
//!
//! The reader that produces them (the parser, the tail reader and the `Transcripts` service) lives
//! in `nakama_core::transcript`. Items do not name transcript line types, so another source (an
//! owned session's live stream, V2) can produce the same items later (PRD 08 FR-8a). Every item and
//! field is serialized in `snake_case`, with the item's kind under `kind`.
//!
//! TypeScript reads JSON numbers as `number`, never `bigint`: 64-bit fields are declared to specta
//! as `u32`, as [`crate::Timestamp`] is (specta refuses 64-bit integers by default; the values
//! stay far below 2^53). A tool's input, any JSON, is declared as [`JsonValue`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Plan, PlanChange};

/// One entry of the conversation, in the order it was written.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Item {
    /// Stable id: the same item keeps it when an update replaces it
    /// (`nakama_core`'s `Changes::updated`).
    pub id: String,
    /// When it was written, in milliseconds since the Unix epoch, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub at_ms: Option<i64>,
    /// What it is.
    #[serde(flatten)]
    pub body: ItemBody,
}

/// What an [`Item`] is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Prompt {
    /// The text as written, without any wrapper the agent added.
    pub text: String,
    /// Images attached to it: where each is, never its data ([`Image`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    /// Who wrote it.
    pub author: PromptAuthor,
    /// It arrived while a turn was running and joined that turn instead of starting one.
    #[serde(skip_serializing_if = "is_false")]
    pub mid_turn: bool,
}

/// Who wrote a [`Prompt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct InboxPrompt {
    /// When the agent received it, in milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub sent_at_ms: Option<i64>,
    /// Whether `nakama_core`'s `SentMessages` recognised it as one Nakama sent.
    pub sent_from_nakama: bool,
}

/// A message from another session that came with its address ("Message from another session").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub sent_at_ms: Option<i64>,
    /// It arrived while a turn was running and joined that turn.
    #[serde(skip_serializing_if = "is_false")]
    pub mid_turn: bool,
}

/// What a finished background task was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TaskUsage {
    /// Tokens the sub-agent used.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub tokens: Option<u64>,
    /// Tool calls it made.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub tool_uses: Option<u64>,
    /// How long it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub duration_ms: Option<u64>,
}

/// Which model response an assistant item came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AssistantText {
    /// The text: markdown for a reply.
    pub text: String,
    /// The response it is part of.
    pub response: Response,
}

/// Where a tool call stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Decision {
    /// Whether the call was allowed.
    pub allowed: bool,
    /// Who decided.
    pub by: DecidedBy,
}

/// A sub-agent a tool call launched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SubagentLaunch {
    /// The sub-agent's id, which names its own transcript (`nakama_core`'s `subagent_transcript`).
    pub agent_id: String,
    /// Whether it runs in the background: its result comes back later as a
    /// [`ItemBody::TaskResult`].
    pub background: bool,
}

/// A tool call and its result.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolCall {
    /// The call's id, which its result and any task notification name.
    pub tool_use_id: String,
    /// The tool's name.
    pub name: String,
    /// The tool's input, as the agent wrote it, with every string cut to [`MAX_INPUT_CHARS`]:
    /// enough for a command, a path or a pattern, not a whole file being written.
    #[cfg_attr(feature = "specta", specta(type = JsonValue))]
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
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub duration_ms: Option<u64>,
    /// The sub-agent it launched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentLaunch>,
    /// The id of the background command it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_task_id: Option<String>,
    /// Images in the result: where each is, never its data ([`Image`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
}

/// The most characters of a tool's output an item carries.
pub const MAX_OUTPUT_CHARS: usize = 100_000;

/// The most characters of each string in a tool's input an item carries.
pub const MAX_INPUT_CHARS: usize = 4_096;

/// The largest image the view shows, in bytes once decoded: twice the 5 MB the Claude API takes
/// for one image, so any image the agent was sent fits.
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// The widest or tallest image the view shows, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 8_000;

/// The most pixels an image the view shows may have: about 160 MB once decoded to RGBA.
pub const MAX_IMAGE_PIXELS: u64 = 40_000_000;

/// An image in a prompt or a tool's result.
///
/// An item carries where the image is and what it is, never its data, so a feed update stays
/// small however many images the conversation holds. The view asks for one image's data when it
/// shows it (the app's `conversation_image` command, with [`Self::at`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Image {
    /// Its type, when it is one the view shows. `None` for any other type, which is never shown
    /// and whose name is not carried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<ImageType>,
    /// Its size in bytes, decoded.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub bytes: u64,
    /// Its width in pixels, as its header says, when it could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Its height in pixels, as its header says, when it could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Why it is not shown, when it is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<ImageRefused>,
    /// Where it is, to ask for its data. `None` when it is not shown ([`Self::refused`]), or when
    /// it was read from a line whose place in the file is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<ImageAt>,
}

/// Why an [`Image`] is not shown. Checked in this order, so the first that applies is the one
/// given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ImageRefused {
    /// Its type is not PNG, JPEG, GIF or WebP.
    Type,
    /// Its data is not given as standard base64 in the transcript (a URL, say).
    Encoding,
    /// Larger than [`MAX_IMAGE_BYTES`].
    Size,
    /// Its bytes do not start as its type's do, so another decoder would read them.
    Contents,
    /// Wider or taller than [`MAX_IMAGE_SIDE`], or more than [`MAX_IMAGE_PIXELS`] in all.
    Dimensions,
}

/// The image types the view shows. Any other type, SVG among them, is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ImageType {
    /// PNG.
    #[serde(rename = "image/png")]
    Png,
    /// JPEG.
    #[serde(rename = "image/jpeg")]
    Jpeg,
    /// GIF.
    #[serde(rename = "image/gif")]
    Gif,
    /// WebP.
    #[serde(rename = "image/webp")]
    Webp,
}

impl ImageType {
    /// The type named `media_type`, ignoring ASCII case, when it is one the view shows.
    #[must_use]
    pub fn parse(media_type: &str) -> Option<Self> {
        [Self::Png, Self::Jpeg, Self::Gif, Self::Webp]
            .into_iter()
            .find(|kind| kind.as_str().eq_ignore_ascii_case(media_type))
    }

    /// Its media type, as a `data:` URL names it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

/// Where an [`Image`] is in its transcript: the line, and the content block in it.
///
/// Reading it again checks the block is still an image the view shows, of [`Self::bytes`], so a
/// transcript rewritten since cannot make it read something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ImageAt {
    /// Where the line starts, in bytes from the start of the file.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub line_at: u64,
    /// The line's length in bytes, without its newline.
    pub line_bytes: u32,
    /// Which block of the message's content: the image, or the tool result that holds it.
    pub block: u32,
    /// For an image in a tool result, which block of the result's content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    /// The image's size in bytes, decoded: what is there now must be as large.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub bytes: u64,
}

/// One image's data, as the view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ImageData {
    /// Its type.
    pub media_type: ImageType,
    /// The image, base64-encoded: only the base64 alphabet and `=` padding, so it can go into a
    /// `data:` URL as it is.
    pub base64: String,
}

/// One question of an `AskUserQuestion` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Answer {
    /// The question it answers.
    pub question: String,
    /// The answer as the agent records it; `None` when the user skipped the question (Desktop's
    /// "Skipped", written `"[No preference]"`).
    pub answer: Option<String>,
}

/// What became of an `AskUserQuestion` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlanEdit {
    /// It set the whole plan.
    Replace,
    /// It moved progress.
    Progress(PlanChange),
}

/// A change to the agent's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Compaction {
    /// `manual` or `auto`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// Context tokens before.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub pre_tokens: Option<u64>,
    /// Context tokens after.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub post_tokens: Option<u64>,
    /// The summary the conversation continues from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// A slash command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Notice {
    /// The notice's level, as the agent names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// The notice.
    pub text: String,
}

/// One model response's usage, counted once however many items it was written as (USG-5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ResponseUsage {
    /// The response's id.
    pub message_id: String,
    /// The model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// When the response's first item was written, in milliseconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub at_ms: Option<i64>,
    /// Its usage.
    pub usage: Usage,
}

/// A response's token usage, as the agent reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Usage {
    /// Input tokens not read from or written to the cache.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub input_tokens: u64,
    /// Output tokens.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub output_tokens: u64,
    /// Input tokens written to the cache.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the cache.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub cache_read_input_tokens: u64,
    /// Of the cache writes, those kept 5 minutes.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub cache_creation_5m_tokens: u64,
    /// Of the cache writes, those kept 1 hour.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub cache_creation_1h_tokens: u64,
    /// Of the output, thinking tokens.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub thinking_tokens: u64,
    /// Web searches the server ran.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub web_search_requests: u64,
    /// Web fetches the server ran.
    #[cfg_attr(feature = "specta", specta(type = u32))]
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
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct QueuedPrompt {
    /// Its text, as queued.
    pub text: String,
    /// When it was queued.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub at_ms: Option<i64>,
}

/// Facts about the whole conversation rather than one item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
    /// The agent's plan as the conversation leaves it: Claude Desktop's newest `update_plan`
    /// with the progress since, the step in progress done once a `wrap_up` ends the turn. `None`
    /// until an `update_plan` is read; without steps once one cleared the plan. Written as the
    /// agent works, so it holds even when the hooks that report the plan never reached Nakama.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// When [`Self::plan`] last changed, in milliseconds since the Unix epoch, when known: the
    /// hooks' plan (Claude Code's `TodoWrite` too) replaces it when that is newer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub plan_at_ms: Option<i64>,
}

/// What was read, and what was left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ParseStats {
    /// Lines read.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub lines: u64,
    /// Lines of a kind the view does not show, by kind.
    #[cfg_attr(feature = "specta", specta(type = BTreeMap<String, u32>))]
    pub skipped: BTreeMap<String, u64>,
    /// Lines of a kind this version does not know, by kind.
    #[cfg_attr(feature = "specta", specta(type = BTreeMap<String, u32>))]
    pub unknown: BTreeMap<String, u64>,
    /// Lines that were not a JSON object.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub malformed: u64,
    /// Lines longer than the reader takes (`nakama_core`'s `MAX_LINE_BYTES`), left unread.
    #[cfg_attr(feature = "specta", specta(type = u32))]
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

/// The UI's name for one open conversation.
pub type ConversationId = u64;

/// Which transcript to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TranscriptSource {
    /// A session's transcript, at its `transcript_path`.
    Session {
        /// The transcript's path.
        path: PathBuf,
    },
    /// A sub-agent's own transcript, beside its session's.
    Subagent {
        /// The session's transcript path.
        session_transcript: PathBuf,
        /// The sub-agent's id ([`SubagentLaunch::agent_id`]).
        agent_id: String,
    },
}

/// What the UI asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Start reading a transcript, replacing whatever `conversation` read before.
    Open {
        /// The UI's name for it, which every event about it carries.
        #[cfg_attr(feature = "specta", specta(type = u32))]
        conversation: ConversationId,
        /// What to read.
        source: TranscriptSource,
    },
    /// Stop reading it. No event about it follows.
    Close {
        /// The conversation to close.
        #[cfg_attr(feature = "specta", specta(type = u32))]
        conversation: ConversationId,
    },
}

/// One change to an open conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Event {
    /// The conversation it is about.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub conversation: ConversationId,
    /// What changed.
    #[serde(flatten)]
    pub body: EventBody,
}

/// What changed in a conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
// `ConversationChange` in TypeScript, apart from the session events' `EventBody`. The name never
// reaches the JSON: the enum is tagged by `event`. specta 2.0.0-rc.28 takes a type's name only
// from `serde(rename)`: it refuses `specta(rename)` on a type and points to serde's.
#[serde(
    rename = "ConversationChange",
    tag = "event",
    rename_all = "snake_case"
)]
pub enum EventBody {
    /// Forget every item, the conversation's facts and every usage record: what follows is the
    /// whole conversation again. Every open starts with one (so a reused [`ConversationId`] starts
    /// clean), and one follows when the transcript is replaced or rewritten. A [`Self::Meta`]
    /// always follows a reset, and usage is reported again, so USG-5 must drop what it counted
    /// for the conversation before.
    Reset,
    /// Items added or changed.
    Items {
        /// New items, after every item before them.
        appended: Vec<Item>,
        /// Items sent before that changed, each whole, to replace by [`Item::id`].
        updated: Vec<Item>,
        /// Responses whose usage is new, each once.
        usage: Vec<ResponseUsage>,
        /// What was read so far.
        stats: ParseStats,
    },
    /// The conversation's facts changed.
    Meta {
        /// The facts now.
        meta: ConversationMeta,
    },
    /// Every line written so far has been read: the first read is complete. A long transcript is
    /// read over several polls, each sending its items, before this. Sent again when the read
    /// after each [`Self::Reset`] is complete.
    Loaded {
        /// What was read.
        stats: ParseStats,
    },
    /// The transcript cannot be read (PRD 08 FR-8). Items already sent still hold; reading
    /// resumes when the file is back.
    Unavailable {
        /// Why.
        reason: Unavailable,
    },
}

/// Why a transcript cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// There is no file at the path.
    Missing,
    /// The file is there but cannot be read.
    Unreadable,
}

/// Any JSON value, as TypeScript sees a tool's input: what specta is told [`ToolCall::input`]
/// is. Never built; only its type is read.
#[cfg(feature = "specta")]
#[derive(Debug, Serialize, specta::Type)]
#[allow(dead_code, reason = "only its type is exported")]
#[serde(untagged)]
pub enum JsonValue {
    /// `null`.
    Null(()),
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Number(u32),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object.
    Object(BTreeMap<String, JsonValue>),
}

#[cfg(test)]
mod tests {
    use crate::{batch_schema, response_schema};

    #[test]
    fn the_wire_schemas_leave_the_transcript_types_out() {
        let schemas = format!("{}{}", batch_schema(), response_schema());
        for name in [
            "ConversationMeta",
            "ItemBody",
            "ConversationChange",
            "TranscriptSource",
            "ParseStats",
        ] {
            assert!(!schemas.contains(name), "the wire schema names {name}");
        }
    }
}
