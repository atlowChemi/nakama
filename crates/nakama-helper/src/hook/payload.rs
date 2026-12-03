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

use nakama_schema::INPUT_DIGEST_HEX;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use super::desktop::SessionIds;
use super::folders::Command;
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
    #[serde(rename = "prompt", deserialize_with = "lenient::prompt")]
    pub prompt: Option<lenient::Prompt>,
    /// Tool hooks: the tool's name.
    #[serde(deserialize_with = "lenient::text")]
    pub tool_name: Option<String>,
    /// Tool hooks: the tool call's id.
    #[serde(deserialize_with = "lenient::text")]
    pub tool_use_id: Option<String>,
    /// Tool hooks and `PermissionRequest`: the few input fields a one-line summary, a question
    /// or Desktop's enrichment is built from, and a digest of the whole input.
    #[serde(deserialize_with = "tool_input")]
    pub tool_input: Option<ToolInput>,
    /// Tool hooks and `PermissionRequest` inside a sub-agent: the sub-agent's id.
    /// `SubagentStart` and `SubagentStop`: the sub-agent that started or stopped.
    #[serde(deserialize_with = "lenient::text")]
    pub agent_id: Option<String>,
    /// `SubagentStart` and `SubagentStop`: the sub-agent's type. Blank for a compaction, which is
    /// no sub-agent.
    #[serde(deserialize_with = "lenient::text")]
    pub agent_type: Option<String>,
    /// `Notification`: its type (`permission_prompt`, `idle_prompt`, …).
    #[serde(deserialize_with = "lenient::text")]
    pub notification_type: Option<String>,
    /// `Notification`: Claude Code's message. `Elicitation`: the MCP server's question, in full.
    #[serde(deserialize_with = "lenient::text")]
    pub message: Option<String>,
    /// `Elicitation` and `ElicitationResult`: the MCP server asking.
    #[serde(deserialize_with = "lenient::text")]
    pub mcp_server_name: Option<String>,
    /// `Elicitation`: the form's fields, for their titles and choices only.
    #[serde(deserialize_with = "lenient::object")]
    pub requested_schema: Option<FormSchema>,
    /// `PostToolUse`: the Desktop session ids in the tool's response, and the sub-agent an `Agent`
    /// call started in the background, and nothing else of it ([`SessionIds`]). The ids are used
    /// only for Desktop's start tools ([`super::desktop`]), whose response names the session they
    /// started.
    pub tool_response: SessionIds,
    /// `Stop`: the agent's last message, already cut to the preview length while parsing.
    #[serde(
        rename = "last_assistant_message",
        deserialize_with = "lenient::message_preview"
    )]
    pub last_message_preview: Option<String>,
    /// `Stop`: the tasks still running in the background, for the sub-agents among them
    /// ([`BackgroundTask`]). Nothing else of a task is read: its description and command never
    /// leave.
    #[serde(deserialize_with = "lenient::list")]
    pub background_tasks: Option<Vec<BackgroundTask>>,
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
    #[serde(rename = "toolInput", deserialize_with = "tool_input")]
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

/// The input fields tool summaries use ([`super::summary`]), each kept to its first line, the
/// questions of `AskUserQuestion`, and a digest of the whole input.
///
/// Everything else in a tool's input (file contents, edit strings, a command's other lines) is
/// skipped.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ToolInput {
    /// A digest of the input's JSON text exactly as the agent sent it ([`digest`]): the same call
    /// gives the same digest in `PreToolUse` and `PermissionRequest`, which is how the backend
    /// ties the two (spec question Q4). Never the input itself.
    #[serde(skip)]
    pub digest: Option<String>,
    /// `AskUserQuestion`: the questions, each with its options.
    #[serde(deserialize_with = "lenient::list")]
    pub questions: Option<Vec<AskedQuestion>>,
    /// Desktop's `wrap_up` ([`super::desktop::WRAP_UP`]): the question that ends the turn, in
    /// full. Its `recap` is never read.
    #[serde(deserialize_with = "lenient::text")]
    pub ask: Option<String>,
    /// Desktop's `wrap_up`: the answers offered as buttons, and the app's own actions
    /// ([`Choice::action`]), which are not answers.
    #[serde(deserialize_with = "lenient::list")]
    pub actions: Option<Vec<Choice>>,
    /// Desktop's `update_plan` ([`super::desktop::UPDATE_PLAN`]): the whole plan.
    #[serde(deserialize_with = "lenient::list")]
    pub items: Option<Vec<PlanItem>>,
    /// Claude Code's `TodoWrite` ([`super::todos::TODO_WRITE`]): the whole todo list, as a plan.
    #[serde(deserialize_with = "lenient::list")]
    pub todos: Option<Vec<PlanItem>>,
    /// Desktop's `update_plan`: complete the step in progress and start the next.
    #[serde(deserialize_with = "lenient::flag")]
    pub advance: Option<bool>,
    /// Desktop's `update_plan`: steps completed, by 1-based position.
    #[serde(deserialize_with = "lenient::position_list")]
    pub done: Option<Vec<u32>>,
    /// Desktop's `update_plan`: the step started, by 1-based position.
    #[serde(deserialize_with = "lenient::position")]
    pub start: Option<u32>,
    /// `Bash`: its first line, and the folders it `cd`s into ([`super::folders`]).
    #[serde(deserialize_with = "lenient::command")]
    pub command: Option<Command>,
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

/// One question of an `AskUserQuestion` call.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct AskedQuestion {
    /// The question, in full.
    #[serde(deserialize_with = "lenient::text")]
    pub question: Option<String>,
    /// Whether several options may be chosen.
    #[serde(rename = "multiSelect", deserialize_with = "lenient::flag")]
    pub multi_select: Option<bool>,
    /// The options offered.
    #[serde(deserialize_with = "lenient::list")]
    pub options: Option<Vec<Choice>>,
}

/// One of `Stop`'s `background_tasks`: a sub-agent (`type: "subagent"`) or a background shell
/// (`"shell"`), with its status (`"running"`, HKH-P1b).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BackgroundTask {
    /// The task's id: a sub-agent's `agent_id`.
    #[serde(deserialize_with = "lenient::text")]
    pub id: Option<String>,
    /// The kind of task.
    #[serde(rename = "type", deserialize_with = "lenient::text")]
    pub kind: Option<String>,
    /// Whether it still runs.
    #[serde(deserialize_with = "lenient::text")]
    pub status: Option<String>,
    /// A sub-agent's type.
    #[serde(deserialize_with = "lenient::text")]
    pub agent_type: Option<String>,
}

/// One step of Desktop's `update_plan`, or one todo of Claude Code's `TodoWrite`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PlanItem {
    /// What the step does, in full.
    #[serde(deserialize_with = "lenient::text")]
    pub content: Option<String>,
    /// `pending`, `in_progress` or `completed`.
    #[serde(deserialize_with = "lenient::text")]
    pub status: Option<String>,
}

/// One option of a question: a label and an optional description, in full.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// The option's label.
    #[serde(deserialize_with = "lenient::text")]
    pub label: Option<String>,
    /// Desktop's `wrap_up`: the app action a button runs (`commit`, `create_pr`, …). Such a
    /// button is the app's, not a reply the agent offered.
    #[serde(deserialize_with = "lenient::text")]
    pub action: Option<String>,
    /// What the option means.
    #[serde(deserialize_with = "lenient::text")]
    pub description: Option<String>,
}

/// An MCP form's schema (`Elicitation`'s `requested_schema`): its fields, in order, for their
/// titles and choices. Nothing else of it is read.
#[derive(Debug, Default)]
pub struct FormSchema {
    /// The form's fields: each name with its title and choices.
    pub fields: Vec<(String, FormField)>,
}

/// One field of an MCP form.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct FormField {
    /// The field's title.
    #[serde(deserialize_with = "lenient::text")]
    pub title: Option<String>,
    /// The field's choices, when it offers some.
    #[serde(rename = "enum", deserialize_with = "lenient::text_list")]
    pub choices: Option<Vec<String>>,
}

impl<'de> Deserialize<'de> for FormSchema {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// The schema object: only `properties` is read.
        #[derive(Deserialize)]
        struct Schema {
            #[serde(default, deserialize_with = "lenient::object")]
            properties: Option<Fields>,
        }
        Schema::deserialize(deserializer).map(|schema| Self {
            fields: schema.properties.map(|fields| fields.0).unwrap_or_default(),
        })
    }
}

/// A form's `properties` object, in order: each field read leniently, one of another type
/// skipped.
struct Fields(Vec<(String, FormField)>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldsVisitor;

        impl<'de> serde::de::Visitor<'de> for FieldsVisitor {
            type Value = Fields;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Fields, A::Error> {
                let mut fields = Vec::new();
                while let Some(name) = map.next_key::<String>()? {
                    let field: Field = map.next_value()?;
                    if let Some(field) = field.0 {
                        fields.push((name, field));
                    }
                }
                Ok(Fields(fields))
            }
        }

        /// One field, or `None` when it is not an object.
        struct Field(Option<FormField>);

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                lenient::object(deserializer).map(Self)
            }
        }

        deserializer.deserialize_map(FieldsVisitor)
    }
}

/// Reads a tool input: its fields leniently ([`lenient::object`]), and the [`digest`] of its
/// exact text. Anything other than an object reads as absent.
fn tool_input<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<ToolInput>, D::Error> {
    let raw = <&RawValue>::deserialize(deserializer)?;
    let text = raw.get();
    let mut fields = serde_json::Deserializer::from_str(text);
    let Ok(Some(mut input)) = lenient::object::<_, ToolInput>(&mut fields) else {
        return Ok(None);
    };
    input.digest = Some(digest(text.as_bytes()));
    Ok(Some(input))
}

/// The input digest: the first [`INPUT_DIGEST_HEX`] lowercase hex digits of the SHA-256 of
/// `bytes`.
pub fn digest(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    let mut hex = String::with_capacity(INPUT_DIGEST_HEX);
    for byte in hash.iter().take(INPUT_DIGEST_HEX / 2) {
        hex.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        hex.push(char::from_digit(u32::from(byte & 0xf), 16).unwrap_or('0'));
    }
    hex
}
