//! Reading a session's conversation from its transcript (PRD 08, CNV-1).
//!
//! The transcript is read in place, only while a conversation is open, and nothing from it is
//! stored (FR-3): items live in memory and in the events handed to the UI.
//!
//! The items, commands and events themselves live in `nakama_schema::transcript`, where the app's
//! TypeScript bindings come from; they are re-exported here.
//!
//! - [`Parser`] turns transcript lines into conversation [`Item`]s, the line types probe CNV-P1
//!   found (`docs/probes/CNV-P1-transcripts.md`). Lines of a kind the view does not show are
//!   counted as skipped; lines of a kind it does not know are counted as unknown; neither is fatal
//!   (FR-4).
//! - [`Tail`] reads a transcript as it grows, holding back a half-written last line and starting
//!   over when the file is replaced or cut short.
//! - [`Transcripts`] runs the UI's [`Command`]s and sends [`Event`]s for each open conversation
//!   (FR-6). Items do not name transcript line types, so another source can produce them later
//!   (FR-8a).
//!
//! # How lines become items
//!
//! | Item                                  | From                                                                                |
//! | ------------------------------------- | ----------------------------------------------------------------------------------- |
//! | [`ItemBody::Prompt`], human           | `user` with string content, `origin.kind: "human"` (or no origin)                   |
//! | [`ItemBody::Prompt`], inbox           | `user` with `origin.kind: "peer"` and no address: Nakama's raw text (RPL-3)         |
//! | [`ItemBody::PeerMessage`]             | `user` with `origin.kind: "peer"` and an address or `<cross-session-message>`       |
//! | [`ItemBody::TaskResult`]              | `user` with `origin.kind: "task-notification"`, joined to its call by `tool-use-id` |
//! | either of the three above, mid-turn   | `attachment` of type `queued_command`                                               |
//! | [`ItemBody::Text`], [`ItemBody::Thinking`] | `assistant` `text` and `thinking` blocks                                       |
//! | [`ItemBody::ToolCall`]                | `assistant` `tool_use`, updated by the `user` `tool_result` with its id             |
//! | [`ItemBody::Question`]                | an `AskUserQuestion` call; its result says answered, skipped or declined            |
//! | [`ItemBody::PlanUpdate`], [`ItemBody::Recap`] | Desktop's `update_plan` and `wrap_up` calls                                 |
//! | [`ItemBody::Interrupt`]               | a `user` `text` block `[Request interrupted by user…]`                              |
//! | [`ItemBody::Compaction`]              | `system` `compact_boundary`, joined by the `isCompactSummary` line                  |
//! | [`ItemBody::SlashCommand`]            | `<command-name>` and `<local-command-stdout>` lines, or `system` `local_command`    |
//! | [`ItemBody::ShellCommand`]            | the terminal's `!` mode: `<bash-input>`, then `<bash-stdout>` and `<bash-stderr>`    |
//! | [`ItemBody::Notice`]                  | `system` `informational`                                                            |
//!
//! Images in prompts and tool results are carried by place, not data ([`Image`]);
//! [`read_image`] reads one when the view shows it.
//!
//! [`ConversationMeta`] carries the title (`custom-title`, `ai-title`), the permission mode and the
//! prompts waiting in the queue (`queue-operation`). [`ResponseUsage`] carries each assistant
//! response's usage once, however many lines it was written as (USG-5).
//!
//! # Privacy
//!
//! `session-owner` lines and `credential_org` attachments hold account and organization ids. The
//! parser reads neither beyond their `type`, so no item, count, log or error can hold them.

mod image;
mod item;
mod line;
mod parse;
mod sniff;
mod stream;
mod subagent;
mod tail;
mod text;

pub use image::{ImageError, read_image};
pub use item::{
    Answer, AskedQuestion, AssistantText, Command, Compaction, ConversationId, ConversationMeta,
    DecidedBy, Decision, Event, EventBody, Image, ImageAt, ImageData, ImageRefused, ImageType,
    InboxPrompt, Item, ItemBody, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE,
    MAX_INPUT_CHARS, MAX_OUTPUT_CHARS, Notice, ParseStats, PeerMessage, PlanEdit, PlanUpdate,
    Prompt, PromptAuthor, Question, QuestionOutcome, QueuedPrompt, Recap, Response, ResponseUsage,
    ShellCommand, SlashCommand, SubagentLaunch, TaskKind, TaskResult, TaskUsage, ToolCall,
    ToolStatus, TranscriptSource, Unavailable, Usage,
};
pub use parse::{
    ASK_USER_QUESTION, Changes, InboxMessage, Parser, SentMessages, TranscriptKind, UPDATE_PLAN,
    WRAP_UP,
};
pub use stream::{Conversation, DEFAULT_POLL_INTERVAL, ITEMS_PER_EVENT, Sink, Transcripts};
pub use subagent::{SubagentMeta, subagent_meta, subagent_transcript};
pub use tail::{Chunk, MAX_BYTES_PER_READ, MAX_LINE_BYTES, Progress, Tail};

#[cfg(test)]
mod tests;
