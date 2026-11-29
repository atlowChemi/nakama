//! Claude Desktop details the helper relies on (PRD 04 FR-10, spec: "Hook data only").
//!
//! None of these are documented. Each is read defensively, and when one changes Nakama loses only
//! what it adds: no Desktop title (Home falls back to the latest prompt), or no link to the
//! session that started this one.
//!
//! - [`HOST_SESSION_ID_ENV`] and [`HOST_TITLE_ENV`]: Desktop sets them in the environment of every
//!   Claude Code process it starts, and hooks inherit them. They are read once per hook into the
//!   envelope's `host_session_id` and `host_title`.
//! - [`START_SESSION_TOOLS`]: the MCP tools a Desktop session calls to start another one. Their
//!   `PostToolUse` carries the new session's title in `tool_input.title`, and a `tool_response`
//!   whose text holds `session_id: local_<uuid>`: the new session's [`HOST_SESSION_ID_ENV`].
//!   Only that id ([`SessionIds`]) and the title are read; the rest of the call (its prompt, its
//!   background, any other output) is skipped while parsing and never held.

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

/// What precedes the new session's id in a start tool's response.
const ID_LABEL: &str = "session_id: ";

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

/// The Desktop session ids found in a tool response, by [`ids_in`].
///
/// Read leniently from the response's string form or content-block form (`[{"type": "text",
/// "text": "…"}]`, bare or under an object's `content`); every other value, and every other field,
/// is skipped. Holds at most [`SessionIds::MAX`] distinct ids, which is enough to tell one from
/// several.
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
        for id in ids_in(text) {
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

/// Every `session_id: local_<uuid>` in `text`, yielding `local_<uuid>`.
///
/// Strict: the label must start a word (so `parent_session_id: …` does not count), be followed by
/// exactly one space, and the id must be `local_` and a UUID in its canonical 8-4-4-4-12 hex form,
/// not followed by another letter, digit, `_` or `-`.
pub fn ids_in(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(ID_LABEL).filter_map(move |(at, _)| {
        let starts_word = text[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !is_word(before));
        let id_at = at + ID_LABEL.len();
        let id = text.get(id_at..id_at + ID_PREFIX.len() + UUID_LEN)?;
        let ends_word = text[id_at + id.len()..]
            .chars()
            .next()
            .is_none_or(|after| !is_word(after) && after != '-');
        (starts_word && ends_word && id.strip_prefix(ID_PREFIX).is_some_and(is_uuid)).then_some(id)
    })
}

/// Length of a UUID in its canonical form.
const UUID_LEN: usize = 36;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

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
        while let Some(key) = map.next_key::<Key>()? {
            if key == Key::Content {
                map.next_value_seed(BlocksSeed(&mut *self.0))?;
            } else {
                map.next_value::<IgnoredAny>()?;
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

/// The keys of a response object: only `content` is read.
#[derive(Debug, PartialEq, Eq)]
enum Key {
    Content,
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
                Ok(if value == "content" {
                    Key::Content
                } else {
                    Key::Other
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

    #[test]
    fn finds_the_id_after_its_label() {
        let text = format!("Started.\nsession_id: {ID}\nname: fix-login");
        assert_eq!(ids_in(&text).collect::<Vec<_>>(), [ID]);
        assert_eq!(ids_in(&format!("session_id: {ID}")).count(), 1);
        assert_eq!(ids_in(&format!("(session_id: {ID})")).count(), 1);
        let hex = "local_abcdef01-2345-4789-abcd-ef0123456789";
        assert_eq!(ids_in(&format!("session_id: {hex}")).count(), 1);
        let upper = hex.to_uppercase().replace("LOCAL", "local");
        assert_eq!(ids_in(&format!("session_id: {upper}")).count(), 1);
    }

    #[test]
    fn rejects_near_misses() {
        for text in [
            format!("parent_session_id: {ID}"),
            format!("xsession_id: {ID}"),
            format!("session_id:{ID}"),
            format!("session_id:  {ID}"),
            format!("session_id: {ID}0"),
            format!("session_id: {ID}-x"),
            format!("session_id: {ID}_x"),
            format!("session_id: {}", &ID[..ID.len() - 1]),
            format!("session_id: {}", ID.replace("local_", "remote_")),
            format!("session_id: {}", ID.replace('-', "")),
            format!("session_id: {}", ID.replace("0000-4000", "0000x4000")),
            "session_id: local_zzzzzzzz-0000-4000-8000-000000000001".to_owned(),
            format!("task_id: {ID}"),
            "session_id: local_é".to_owned(),
            String::new(),
        ] {
            assert_eq!(ids_in(&text).count(), 0, "{text}");
        }
    }

    #[test]
    fn reads_the_string_form() {
        assert_eq!(
            read(&format!(r#""ok\nsession_id: {ID}""#)).as_deref(),
            Some(ID)
        );
    }

    #[test]
    fn reads_the_content_block_forms() {
        let blocks = format!(
            r#"[{{"type": "image", "text": "session_id: {OTHER}"}}, {{"type": "text", "text": "Started. session_id: {ID}"}}]"#
        );
        assert_eq!(read(&blocks).as_deref(), Some(ID));
        let object =
            format!(r#"{{"isError": false, "content": {blocks}, "other": "session_id: {OTHER}"}}"#);
        assert_eq!(read(&object).as_deref(), Some(ID));
    }

    #[test]
    fn the_same_id_twice_is_one_id_and_two_ids_are_none() {
        assert_eq!(
            read(&format!(r#""session_id: {ID} (session_id: {ID})""#)).as_deref(),
            Some(ID)
        );
        assert_eq!(
            read(&format!(r#""session_id: {ID} session_id: {OTHER}""#)),
            None
        );
        assert_eq!(
            read(&format!(
                r#"[{{"type": "text", "text": "session_id: {ID}"}}, {{"type": "text", "text": "session_id: {OTHER}"}}]"#
            )),
            None
        );
    }

    #[test]
    fn other_shapes_read_as_no_id() {
        for json in [
            "null".to_owned(),
            "7".to_owned(),
            "true".to_owned(),
            r#""started""#.to_owned(),
            format!(r#"{{"text": "session_id: {ID}"}}"#),
            format!(r#"{{"stdout": "session_id: {ID}"}}"#),
            format!(r#"{{"content": "session_id: {ID}"}}"#),
            format!(r#"[["session_id: {ID}"]]"#),
            format!(r#"["session_id: {ID}"]"#),
            format!(r#"[{{"type": "text", "text": {{"value": "session_id: {ID}"}}}}]"#),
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
