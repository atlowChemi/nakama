//! Claude Desktop details the helper relies on (PRD 04 FR-10, spec: "Hook data only").
//!
//! None of these are documented. Each is read strictly, so a change mostly costs only what it
//! adds: no Desktop title (Home falls back to the latest prompt), or no link to the session that
//! started this one. The spec's decision "Hook data only" lists the changes that could instead
//! give a wrong link.
//!
//! [`HOST_SESSION_ID_ENV`] is also inherited by processes started from a session's shell (a
//! `claude -p`, a background job). The helper cannot tell, so it forwards `SessionStart`'s
//! `source`, and the backend decides which sessions are a host session's own.
//!
//! - [`HOST_SESSION_ID_ENV`] and [`HOST_TITLE_ENV`]: Desktop sets them in the environment of every
//!   Claude Code process it starts, and hooks inherit them. They are read once per hook into the
//!   envelope's `host_session_id` and `host_title`.
//! - [`START_SESSION_TOOLS`]: the MCP tools a Desktop session calls to start another one. Their
//!   `PostToolUse` carries the new session's title in `tool_input.title`, and a `tool_response`
//!   whose text is Desktop's own sentence for a started session, `Started session "<title>"
//!   (session_id: local_<uuid>, name: <name>). …`: the id is the new session's
//!   [`HOST_SESSION_ID_ENV`]. Only that id ([`SessionIds`], [`started_id`]) and the title are
//!   read; the rest of the call (its prompt, its background, any other output) is skipped while
//!   parsing and never held. A proposal (`Proposed "<title>" (task_id: …)`), an error result and
//!   any other text name no session.
//!
//! The title is echoed inside the sentence and is the caller's own text, so it can contain
//! anything, `session_id: local_…` included. [`started_id`] therefore reads only the sentence's
//! start and the last `" (session_id: ` in it, which follows the title.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::lenient;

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

/// The prefix of a Desktop session id.
const ID_PREFIX: &str = "local_";

/// Whether `tool_name` is one of [`START_SESSION_TOOLS`].
pub fn starts_session(tool_name: &str) -> bool {
    START_SESSION_TOOLS.contains(&tool_name)
}

/// The host session id, from the environment: `None` when unset, empty or not UTF-8.
pub fn host_session_id() -> Option<String> {
    super::non_empty_env(HOST_SESSION_ID_ENV).filter(|id| !id.trim().is_empty())
}

/// The host title, from the environment, trimmed and cut like the payload's titles.
pub fn host_title() -> Option<String> {
    super::non_empty_env(HOST_TITLE_ENV).and_then(|title| lenient::cap_host_title(&title))
}

/// The Desktop session ids found in a tool response, by [`started_id`].
///
/// Read leniently from the response's string form or content-block form (`[{"type": "text",
/// "text": "…"}]`, bare or under an object's `content`); every other value, and every other field,
/// is skipped. An object whose `isError` or `is_error` is `true` names none. Holds at most
/// [`SessionIds::MAX`] distinct ids, which is enough to tell one from several.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SessionIds(Vec<String>);

impl SessionIds {
    /// More than one distinct id already makes the response ambiguous.
    const MAX: usize = 2;

    /// The one id the response names, or `None` when it names none or several.
    pub fn single(self) -> Option<String> {
        let mut ids = self.0.into_iter();
        let id = ids.next()?;
        ids.next().is_none().then_some(id)
    }

    fn add_from(&mut self, text: &str) {
        if let Some(id) = started_id(text) {
            self.add(id);
        }
    }

    fn merge(&mut self, other: &Self) {
        for id in &other.0 {
            self.add(id);
        }
    }

    fn add(&mut self, id: &str) {
        if self.0.len() < Self::MAX && !self.0.iter().any(|seen| seen == id) {
            self.0.push(id.to_owned());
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
/// Strict and anchored: the text must begin with `Started session "`, and the id is read only
/// right after the last `" (session_id: ` (the title before it may contain `"`, `(` or a crafted
/// `session_id:` of its own). The id must be `local_` and a UUID in its canonical 8-4-4-4-12 hex
/// form, followed by `,` or `)`. Anything else, such as a proposal's `task_id`, is `None`.
pub fn started_id(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix(STARTED_PREFIX)?;
    let id_at = rest.rfind(ID_MARKER)? + ID_MARKER.len();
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
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::Content => map.next_value_seed(BlocksSeed(&mut ids))?,
                Key::IsError => is_error |= map.next_value_seed(FlagSeed)?,
                Key::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        if !is_error {
            self.0.merge(&ids);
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
                self.0.merge(&ids);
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

/// The keys of a response object: only `content` and the error flag are read.
#[derive(Debug, PartialEq, Eq)]
enum Key {
    Content,
    IsError,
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
            .single()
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

    #[test]
    fn reads_the_id_from_desktops_started_sentence() {
        assert_eq!(started_id(&started("Fix login bug", ID)), Some(ID));
        assert_eq!(
            started_id(&format!("\n  {}", started("Fix login bug", ID))),
            Some(ID)
        );
        let hex = "local_abcdef01-2345-4789-abcd-ef0123456789";
        assert_eq!(started_id(&started("x", hex)), Some(hex));
        let upper = hex.to_uppercase().replace("LOCAL", "local");
        assert_eq!(started_id(&started("x", &upper)), Some(upper.as_str()));
        // Without a name, the id is followed by the closing parenthesis.
        assert_eq!(
            started_id(&format!(
                "Started session \"Fix login bug\" (session_id: {ID})"
            )),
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
            assert_eq!(started_id(&started(&title, ID)), Some(ID), "{title}");
            // A proposal with that title names no session at all.
            assert_eq!(started_id(&proposed(&title)), None, "{title}");
        }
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
            assert_eq!(started_id(&text), None, "{text}");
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
