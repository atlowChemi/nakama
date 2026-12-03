//! Claude Desktop details the helper relies on (PRD 04 FR-10, spec: "Hook data only").
//!
//! None of these are documented. Each is read strictly, so a change mostly costs only what it
//! adds: no Desktop title (Home falls back to the latest prompt), or no link to the session that
//! started this one. The spec's decision "Hook data only" lists the changes that could instead
//! give a wrong link.
//!
//! [`HOST_SESSION_ID_ENV`] is also inherited by processes started from a session's shell (a
//! `claude -p`, a background job). Another agent or an unknown tool forwards neither variable
//! ([`super::guards`]). For a Claude Code run the helper cannot tell, so it forwards
//! `SessionStart`'s `source`, and the backend decides which sessions are a host session's own.
//!
//! - [`HOST_SESSION_ID_ENV`] and [`HOST_TITLE_ENV`]: Desktop sets them in the environment of every
//!   Claude Code process it starts, and hooks inherit them. They are read once per hook into the
//!   envelope's `host_session_id` and `host_title`.
//! - [`START_SESSION_TOOLS`]: the MCP tools a Desktop session calls to start another one. Their
//!   `PostToolUse` carries the new session's title in `tool_input.title`, and a `tool_response`
//!   whose text is Desktop's own sentence for a started session, `Started session "<title>"
//!   (session_id: local_<uuid>, name: <name>). …`: the id is the new session's
//!   [`HOST_SESSION_ID_ENV`]. Only that id ([`SessionIds`], [`started_id`]) and the title are
//!   taken; the rest of the call (its prompt, its background, any other output) is skipped while
//!   parsing and never held, except the sentence itself until the id is read from it. A proposal
//!   (`Proposed "<title>" (task_id: …)`), an error result and any other text name no session.
//!
//! - [`WRAP_UP`] and [`UPDATE_PLAN`] (HKH-4, from HKH-P2): Desktop's turn tools, which Claude Code
//!   reports like any MCP tool. A `wrap_up` with a non-blank `ask` ends the turn with a question
//!   (PRD 04 FR-8): its `PreToolUse` becomes an end-of-turn question whose options are its
//!   `actions[].label`, and the backend shows it once the turn's `Stop` is in. One with a `recap`
//!   only is an ordinary tool call; the recap is never read. A clicked option arrives as the next
//!   prompt, whose text is its label, which closes the question like any prompt. `update_plan`'s
//!   `items` become the session's plan, and `advance`, `done` and `start` a change to it (FR-9).
//! - [`PLACEHOLDER_TITLE`]: the title Desktop hands Claude Code in `session_title` before it
//!   generated one (spec question Q44). From Desktop's own Claude Code it reads as no title.
//!
//! The title is echoed inside the sentence and is the caller's own text, so it can contain
//! anything, `session_id: local_…` included, and so may the session's `name` after the id.
//! [`started_id`] therefore reads the id only from the parenthesis right after the echoed title,
//! found by matching the call's own `tool_input.title`; when the echo does not match it, only a
//! sentence with a single `" (session_id: ` is read.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, EventBody, Plan, PlanChange, PlanStep,
    PlanStepStatus, QuestionOrigin, SessionUpdated,
};

use super::lenient;
use super::payload::{HookPayload, PlanItem, ToolInput};

/// The host app's id for the session running this process: Desktop's `local_<uuid>`.
pub const HOST_SESSION_ID_ENV: &str = "CLAUDE_CODE_HOST_SESSION_ID";

/// The host app's title for the session, as it stood when the process started.
pub const HOST_TITLE_ENV: &str = "CLAUDE_CODE_SESSION_NAME";

/// Desktop's tools that start a new session from the current one.
pub const START_SESSION_TOOLS: [&str; 2] = [
    "mcp__ccd_session__start_session",
    "mcp__ccd_session__hand_off_to_session",
];

/// How Desktop's response to a started session begins, up to the quoted title.
const STARTED_PREFIX: &str = "Started session \"";

/// What follows the quoted title and precedes the new session's id.
const ID_MARKER: &str = "\" (session_id: ";

/// How Claude Code says it was started: Claude Desktop's own Claude Code sets
/// [`DESKTOP_ENTRYPOINT`], a terminal `cli`.
pub const ENTRYPOINT_ENV: &str = "CLAUDE_CODE_ENTRYPOINT";

/// [`ENTRYPOINT_ENV`] in a Claude Code that Claude Desktop runs (HKH-P1's capture). A Claude Code
/// started from its shell sets its own.
pub const DESKTOP_ENTRYPOINT: &str = "claude-desktop";

/// The prefix of a Desktop session id.
const ID_PREFIX: &str = "local_";

/// Desktop's tool that ends a turn, with a recap and sometimes a question.
pub const WRAP_UP: &str = "mcp__ccd_turn__wrap_up";

/// Desktop's tool that shows the agent's plan and its progress.
pub const UPDATE_PLAN: &str = "mcp__ccd_turn__update_plan";

/// The title Desktop sends before it generated one, or after an interrupted first turn.
pub const PLACEHOLDER_TITLE: &str = "New session";

/// `session_title`, unless it is Desktop's [`PLACEHOLDER_TITLE`] from Desktop's own Claude
/// Code (`in_desktop`).
pub fn session_title(title: Option<String>, in_desktop: bool) -> Option<String> {
    title.filter(|title| !(in_desktop && title.trim() == PLACEHOLDER_TITLE))
}

/// Whether a `PreToolUse` is one [`body`] maps: a `wrap_up` that asks, or an `update_plan` with
/// a plan or a change to it.
pub fn enriches(payload: &HookPayload) -> bool {
    let input = payload.tool_input.as_ref();
    match payload.tool_name.as_deref() {
        Some(WRAP_UP) => input.and_then(|input| input.ask.as_ref()).is_some(),
        Some(UPDATE_PLAN) => input.is_some_and(|input| plan_update(input).is_some()),
        _ => false,
    }
}

/// The event body of a `PreToolUse` that [`enriches`]: a `wrap_up`'s end-of-turn question, or
/// `update_plan`'s plan.
pub fn body(payload: HookPayload) -> Option<EventBody> {
    let HookPayload {
        tool_name,
        tool_use_id,
        tool_input,
        prompt_id,
        agent_id,
        ..
    } = payload;
    let input = tool_input?;
    match tool_name.as_deref()? {
        WRAP_UP => {
            let options = input
                .actions
                .unwrap_or_default()
                .into_iter()
                // A button that runs an app action (`commit`, `create_pr`) is the app's own.
                .filter(|action| action.action.is_none())
                .filter_map(|action| {
                    Some(AttentionOption {
                        label: action.label?,
                        description: action.description,
                    })
                })
                .collect();
            Some(EventBody::AttentionRequested(AttentionRequested {
                tool_use_id,
                prompt_id,
                agent_id,
                ..AttentionRequested::new(AttentionRequest::Question {
                    origin: QuestionOrigin::EndOfTurn,
                    question: input.ask?,
                    options,
                    multi_select: false,
                })
            }))
        }
        UPDATE_PLAN => plan_update(&input).map(EventBody::SessionUpdated),
        _ => None,
    }
}

/// `update_plan`'s plan (`items`), else its change (`advance`, `done`, `start`); `None` when it
/// carries neither. Steps with no text or an unknown status are skipped.
fn plan_update(input: &ToolInput) -> Option<SessionUpdated> {
    if let Some(items) = input.items.as_deref() {
        return Some(SessionUpdated {
            plan: Some(plan(items)),
            ..SessionUpdated::default()
        });
    }
    let change = PlanChange {
        advance: input.advance.unwrap_or(false),
        done: input.done.clone().unwrap_or_default(),
        start: input.start,
    };
    (change != PlanChange::default()).then(|| SessionUpdated {
        plan_change: Some(change),
        ..SessionUpdated::default()
    })
}

/// A whole plan from its steps (`update_plan`'s `items`, `TodoWrite`'s `todos`): each step's
/// text and status, `pending`, `in_progress` or `completed`. Steps with no text or an unknown
/// status are skipped.
pub(super) fn plan(items: &[PlanItem]) -> Plan {
    let steps = items
        .iter()
        .filter_map(|item| {
            let status = match item.status.as_deref()? {
                "pending" => PlanStepStatus::Pending,
                "in_progress" => PlanStepStatus::InProgress,
                "completed" => PlanStepStatus::Completed,
                _ => return None,
            };
            Some(PlanStep {
                content: item.content.clone()?,
                status,
            })
        })
        .collect();
    Plan { steps }
}

/// Whether `tool_name` is one of [`START_SESSION_TOOLS`].
pub fn starts_session(tool_name: &str) -> bool {
    START_SESSION_TOOLS.contains(&tool_name)
}

/// The host session id, from [`HOST_SESSION_ID_ENV`]'s value: `None` when it is unset or blank.
pub fn host_session_id(value: Option<String>) -> Option<String> {
    value.filter(|id| !id.trim().is_empty())
}

/// The host title, from [`HOST_TITLE_ENV`]'s value, trimmed and cut like the payload's titles.
pub fn host_title(value: Option<String>) -> Option<String> {
    value.and_then(|title| lenient::cap_host_title(&title))
}

/// The started-session sentences found in a tool response, to read the id from with the call's
/// title ([`SessionIds::single`], [`started_id`]).
///
/// Read leniently from the response's string form or content-block form (`[{"type": "text",
/// "text": "…"}]`, bare or under an object's `content`); every other value, and every other field,
/// is skipped. Only texts that begin like the sentence are kept, at most [`SessionIds::MAX`]; an
/// object whose `isError` or `is_error` is `true` keeps none.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SessionIds {
    sentences: Vec<String>,
    /// More sentences than [`SessionIds::MAX`]: too many to be one start.
    overflow: bool,
    /// Not Desktop's: the `agentId` of a response object that says its sub-agent runs in the
    /// background (`isAsync: true` or `status: "async_launched"`), as Claude Code's `Agent`
    /// call answers (HKH-P1b). Read only from the top-level object.
    background_agent: Option<String>,
}

impl SessionIds {
    /// More sentences than this make the response ambiguous anyway.
    const MAX: usize = 4;

    /// The one session the response names, read with the call's `title`, or `None` when it names
    /// none or several.
    pub fn single(&self, title: Option<&str>) -> Option<String> {
        if self.overflow {
            return None;
        }
        let mut ids = self
            .sentences
            .iter()
            .filter_map(|sentence| started_id(sentence, title));
        let id = ids.next()?;
        ids.all(|other| other == id).then(|| id.to_owned())
    }

    /// The sub-agent a response says it started in the background, if one does
    /// ([`SessionIds::background_agent`]).
    pub fn background_agent(&self) -> Option<&str> {
        self.background_agent.as_deref()
    }

    fn add_from(&mut self, text: &str) {
        if !text.trim_start().starts_with(STARTED_PREFIX) {
            return;
        }
        if self.sentences.len() < Self::MAX {
            self.sentences.push(text.to_owned());
        } else {
            self.overflow = true;
        }
    }

    fn merge(&mut self, other: Self) {
        self.overflow |= other.overflow;
        for sentence in other.sentences {
            self.add_from(&sentence);
        }
    }
}

impl<'de> Deserialize<'de> for SessionIds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut ids = Self::default();
        deserializer.deserialize_any(Response(&mut ids))?;
        Ok(ids)
    }
}

/// The new session's `local_<uuid>`, when `text` is Desktop's sentence for a started session:
/// `Started session "<title>" (session_id: local_<uuid>, name: <name>). …`.
///
/// Strict and anchored: the text must begin with `Started session "`, and the id is read only from
/// the parenthesis right after the echoed title. With the call's `title`, that is where the
/// sentence continues `<title>" (session_id: `; the title and the name may both contain `"`, `(`
/// or a crafted `session_id:`, which this never reads. When the echo does not match `title` (or
/// there is none), the sentence must hold exactly one `" (session_id: `. The id must be `local_`
/// and a UUID in its canonical 8-4-4-4-12 hex form, followed by `,` or `)`. Anything else, such as
/// a proposal's `task_id`, is `None`.
pub fn started_id<'a>(text: &'a str, title: Option<&str>) -> Option<&'a str> {
    let rest = text.trim_start().strip_prefix(STARTED_PREFIX)?;
    let after_title = title
        .and_then(|title| rest.strip_prefix(title))
        .and_then(|after| after.strip_prefix(ID_MARKER));
    let id_at = if let Some(after) = after_title {
        rest.len() - after.len()
    } else {
        let mut markers = rest.match_indices(ID_MARKER);
        let (at, _) = markers.next()?;
        if markers.next().is_some() {
            return None;
        }
        at + ID_MARKER.len()
    };
    let id = rest.get(id_at..id_at + ID_PREFIX.len() + UUID_LEN)?;
    let after = rest[id_at + id.len()..].chars().next()?;
    (matches!(after, ',' | ')') && id.strip_prefix(ID_PREFIX).is_some_and(is_uuid)).then_some(id)
}

/// Length of a UUID in its canonical form.
const UUID_LEN: usize = 36;

/// Whether `text` is a UUID in its canonical form: 32 hex digits in groups of 8-4-4-4-12.
fn is_uuid(text: &str) -> bool {
    text.len() == UUID_LEN
        && text.char_indices().all(|(index, c)| match index {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Reads a tool response: a string is scanned; an array is read as content blocks; an object is
/// read for its `content`. Anything else is skipped.
struct Response<'a>(&'a mut SessionIds);

impl<'de> Visitor<'de> for Response<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<(), E> {
        self.0.add_from(value);
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<(), A::Error> {
        Blocks(self.0).visit_seq(seq)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut ids = SessionIds::default();
        let mut is_error = false;
        let mut agent_id = None;
        let mut is_async = false;
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::Content => map.next_value_seed(BlocksSeed(&mut ids))?,
                Key::IsError => is_error |= map.next_value_seed(FlagSeed)?,
                Key::AgentId => agent_id = map.next_value_seed(TextSeed)?,
                Key::IsAsync => is_async |= map.next_value_seed(FlagSeed)?,
                Key::Status => {
                    is_async |= map.next_value_seed(TextSeed)?.as_deref() == Some(ASYNC_LAUNCHED);
                }
                Key::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        if !is_error {
            self.0.merge(ids);
            if is_async {
                self.0.background_agent = agent_id;
            }
        }
        Ok(())
    }
}

/// An array of content blocks: each `{"type": "text", "text": "…"}` is scanned, every other
/// element skipped. Anything that is not an array is skipped.
struct Blocks<'a>(&'a mut SessionIds);

impl<'de> Visitor<'de> for Blocks<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(block) = seq.next_element_seed(BlockSeed)? {
            if let Some(ids) = block {
                self.0.merge(ids);
            }
        }
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
        lenient::skip_map(map)
    }
}

/// A flag: `true` only for JSON `true`; any other value reads as `false`.
struct FlagSeed;

impl<'de> de::DeserializeSeed<'de> for FlagSeed {
    type Value = bool;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<bool, D::Error> {
        Ok(lenient::flag(deserializer)?.unwrap_or(false))
    }
}

/// Text, in full; any other value reads as `None`.
struct TextSeed;

impl<'de> de::DeserializeSeed<'de> for TextSeed {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        lenient::text(deserializer)
    }
}

/// The `status` of an `Agent` call that started its sub-agent in the background (HKH-P1b).
const ASYNC_LAUNCHED: &str = "async_launched";

struct BlocksSeed<'a>(&'a mut SessionIds);

impl<'de> de::DeserializeSeed<'de> for BlocksSeed<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(Blocks(self.0))
    }
}

/// One content block: the ids in its text when its `type` is `text`, else `None`.
struct BlockSeed;

impl<'de> de::DeserializeSeed<'de> for BlockSeed {
    type Value = Option<SessionIds>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        Ok(lenient::object::<D, Block>(deserializer)?.and_then(Block::ids))
    }
}

/// A content block's two fields that matter. Its text is scanned for ids as it is read, and never
/// copied: a text block holds a tool's own output.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Block {
    #[serde(rename = "type", deserialize_with = "lenient::text")]
    kind: Option<String>,
    #[serde(deserialize_with = "text_ids")]
    text: SessionIds,
}

impl Block {
    fn ids(self) -> Option<SessionIds> {
        (self.kind.as_deref() == Some("text")).then_some(self.text)
    }
}

/// The ids in a string; any other value reads as none.
fn text_ids<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SessionIds, D::Error> {
    let mut ids = SessionIds::default();
    deserializer.deserialize_any(TextIds(&mut ids))?;
    Ok(ids)
}

/// Scans a string for ids; skips any other value.
struct TextIds<'a>(&'a mut SessionIds);

impl<'de> Visitor<'de> for TextIds<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<(), E> {
        self.0.add_from(value);
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<(), A::Error> {
        lenient::skip_seq(seq)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
        lenient::skip_map(map)
    }
}

/// The keys of a response object: only `content` and the error flag are read, and an `Agent`
/// call's sub-agent id and whether it runs in the background.
#[derive(Debug, PartialEq, Eq)]
enum Key {
    Content,
    IsError,
    AgentId,
    IsAsync,
    Status,
    Other,
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeyVisitor;
        impl Visitor<'_> for KeyVisitor {
            type Value = Key;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object key")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Key, E> {
                Ok(match value {
                    "content" => Key::Content,
                    "isError" | "is_error" => Key::IsError,
                    "agentId" => Key::AgentId,
                    "isAsync" => Key::IsAsync,
                    "status" => Key::Status,
                    _ => Key::Other,
                })
            }
        }
        deserializer.deserialize_identifier(KeyVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "local_00000000-0000-4000-8000-000000000001";
    const OTHER: &str = "local_00000000-0000-4000-8000-000000000002";

    fn read(json: &str) -> Option<String> {
        serde_json::from_str::<SessionIds>(json)
            .expect("any JSON value reads")
            .single(None)
    }

    /// Desktop's sentence for a started session, as it returns it to the calling model.
    fn started(title: &str, id: &str) -> String {
        format!(
            "Started session \"{title}\" (session_id: {id}, name: repo-root). It runs on its own; \
             you get a note when it ends a turn."
        )
    }

    /// Desktop's sentence for a proposal.
    fn proposed(title: &str) -> String {
        format!("Proposed \"{title}\" (task_id: task_00000001). The user sees a card to start it.")
    }

    fn background_agent(json: &str) -> Option<String> {
        serde_json::from_str::<SessionIds>(json)
            .expect("any JSON value reads")
            .background_agent()
            .map(str::to_owned)
    }

    #[test]
    fn reads_the_sub_agent_an_agent_call_started_in_the_background() {
        // HKH-P1b: `Agent`'s `PostToolUse` answers at once for a background sub-agent.
        for json in [
            r#"{"isAsync": true, "status": "async_launched", "agentId": "a1", "prompt": "x"}"#,
            r#"{"agentId": "a1", "status": "async_launched"}"#,
            r#"{"agentId": "a1", "isAsync": true}"#,
        ] {
            assert_eq!(background_agent(json).as_deref(), Some("a1"), "{json}");
        }
        // A foreground sub-agent's response, an error, and anything not an object name none.
        for json in [
            r#"{"agentId": "a1", "status": "completed", "content": []}"#,
            r#"{"agentId": "a1", "isAsync": false}"#,
            r#"{"agentId": "a1", "isAsync": true, "isError": true}"#,
            r#"{"status": "async_launched"}"#,
            r#"{"agentId": 7, "isAsync": true}"#,
            r#"[{"agentId": "a1", "isAsync": true}]"#,
            r#""agentId""#,
        ] {
            assert_eq!(background_agent(json), None, "{json}");
        }
    }

    #[test]
    fn reads_the_id_from_desktops_started_sentence() {
        for title in [Some("Fix login bug"), None, Some("another title")] {
            assert_eq!(
                started_id(&started("Fix login bug", ID), title),
                Some(ID),
                "{title:?}"
            );
            assert_eq!(
                started_id(&format!("\n  {}", started("Fix login bug", ID)), title),
                Some(ID)
            );
        }
        let hex = "local_abcdef01-2345-4789-abcd-ef0123456789";
        assert_eq!(started_id(&started("x", hex), Some("x")), Some(hex));
        let upper = hex.to_uppercase().replace("LOCAL", "local");
        assert_eq!(
            started_id(&started("x", &upper), Some("x")),
            Some(upper.as_str())
        );
        // Without a name, the id is followed by the closing parenthesis.
        assert_eq!(
            started_id(
                &format!("Started session \"Fix login bug\" (session_id: {ID})"),
                Some("Fix login bug")
            ),
            Some(ID)
        );
    }

    #[test]
    fn a_crafted_title_cannot_supply_or_hide_the_id() {
        // The title is the caller's text, echoed inside the sentence.
        for title in [
            format!("Look at session_id: {OTHER}"),
            format!("x\" (session_id: {OTHER}, name: y) z"),
            format!("x\" (session_id: {OTHER})"),
            "quote \" and (paren".to_owned(),
            format!("Started session \"y\" (session_id: {OTHER}"),
        ] {
            assert_eq!(
                started_id(&started(&title, ID), Some(&title)),
                Some(ID),
                "{title}"
            );
            // Without the call's title, a sentence with two markers is not read at all.
            let sentence = started(&title, ID);
            let unanchored = started_id(&sentence, None);
            assert!(unanchored.is_none() || unanchored == Some(ID), "{title}");
            // A proposal with that title names no session at all.
            assert_eq!(started_id(&proposed(&title), Some(&title)), None, "{title}");
        }
    }

    #[test]
    fn a_crafted_name_cannot_supply_the_id() {
        // The name follows the id inside the same parenthesis; it must never win.
        let text = format!(
            "Started session \"Fix login bug\" (session_id: {ID}, name: x\" (session_id: {OTHER})). \
             It runs on its own."
        );
        assert_eq!(started_id(&text, Some("Fix login bug")), Some(ID));
        assert_eq!(started_id(&text, None), None, "ambiguous without the title");
        assert_eq!(started_id(&text, Some("Other title")), None);
    }

    #[test]
    fn rejects_everything_but_the_started_sentence() {
        for text in [
            proposed("Fix login bug"),
            format!("Session started.\nsession_id: {ID}"),
            format!("session_id: {ID}"),
            format!("Handed off. session_id: {ID}"),
            format!("Started session \"x\" (task_id: {ID})"),
            format!("Started session \"x\" (session_id:{ID})"),
            format!("Started session \"x\" (session_id: {ID}0)"),
            format!("Started session \"x\" (session_id: {ID}"),
            format!("Started session \"x\" (session_id: {ID}-x)"),
            format!(
                "Started session \"x\" (session_id: {})",
                &ID[..ID.len() - 1]
            ),
            format!(
                "Started session \"x\" (session_id: {})",
                ID.replace("local_", "remote_")
            ),
            format!(
                "Started session \"x\" (session_id: {})",
                ID.replace('-', "")
            ),
            "Started session \"x\" (session_id: local_zzzzzzzz-0000-4000-8000-000000000001)"
                .to_owned(),
            "Started session \"x\" (session_id: local_é)".to_owned(),
            format!("Note: {}", started("x", ID)),
            String::new(),
        ] {
            assert_eq!(started_id(&text, Some("x")), None, "{text}");
            assert_eq!(started_id(&text, None), None, "{text}");
        }
    }

    #[test]
    fn reads_the_string_form() {
        let json = serde_json::to_string(&started("Fix login bug", ID)).unwrap();
        assert_eq!(read(&json).as_deref(), Some(ID));
    }

    #[test]
    fn reads_the_content_block_forms() {
        let text = serde_json::to_string(&started("Fix login bug", ID)).unwrap();
        let other = serde_json::to_string(&started("Other", OTHER)).unwrap();
        let blocks = format!(
            r#"[{{"type": "image", "text": {other}}}, {{"type": "text", "text": {text}}}]"#
        );
        assert_eq!(read(&blocks).as_deref(), Some(ID));
        let object = format!(r#"{{"isError": false, "content": {blocks}, "other": {other}}}"#);
        assert_eq!(read(&object).as_deref(), Some(ID));
    }

    #[test]
    fn an_error_result_names_no_session() {
        let text = serde_json::to_string(&started("Fix login bug", ID)).unwrap();
        let blocks = format!(r#"[{{"type": "text", "text": {text}}}]"#);
        for flag in [r#""isError": true"#, r#""is_error": true"#] {
            assert_eq!(
                read(&format!(r#"{{"content": {blocks}, {flag}}}"#)),
                None,
                "{flag}"
            );
            assert_eq!(
                read(&format!(r#"{{{flag}, "content": {blocks}}}"#)),
                None,
                "{flag}"
            );
        }
        for flag in [
            r#""isError": false"#,
            r#""isError": "true""#,
            r#""is_error": null"#,
        ] {
            assert_eq!(
                read(&format!(r#"{{"content": {blocks}, {flag}}}"#)).as_deref(),
                Some(ID),
                "{flag}"
            );
        }
    }

    #[test]
    fn the_same_id_twice_is_one_id_and_two_ids_are_none() {
        let one = serde_json::to_string(&started("a", ID)).unwrap();
        let again = serde_json::to_string(&started("b", ID)).unwrap();
        let two = serde_json::to_string(&started("c", OTHER)).unwrap();
        let blocks = |a: &str, b: &str| {
            format!(r#"[{{"type": "text", "text": {a}}}, {{"type": "text", "text": {b}}}]"#)
        };
        assert_eq!(read(&blocks(&one, &again)).as_deref(), Some(ID));
        assert_eq!(read(&blocks(&one, &two)), None);
    }

    #[test]
    fn other_shapes_read_as_no_id() {
        let text = serde_json::to_string(&started("Fix login bug", ID)).unwrap();
        for json in [
            "null".to_owned(),
            "7".to_owned(),
            "true".to_owned(),
            r#""started""#.to_owned(),
            format!(r#"{{"text": {text}}}"#),
            format!(r#"{{"stdout": {text}}}"#),
            format!(r#"{{"content": {text}}}"#),
            format!("[[{text}]]"),
            format!("[{text}]"),
            format!(r#"[{{"type": "text", "text": {{"value": {text}}}}}]"#),
        ] {
            assert_eq!(read(&json), None, "{json}");
        }
    }

    #[test]
    fn only_the_start_tools_start_sessions() {
        assert!(starts_session("mcp__ccd_session__start_session"));
        assert!(starts_session("mcp__ccd_session__hand_off_to_session"));
        for other in [
            "mcp__ccd_session__dismiss_task",
            "mcp__ccd_turn__wrap_up",
            "Task",
            "mcp__other__start_session",
            "",
        ] {
            assert!(!starts_session(other), "{other}");
        }
    }
}
