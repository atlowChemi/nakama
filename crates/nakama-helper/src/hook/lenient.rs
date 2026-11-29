//! Lenient readers for hook payload fields.
//!
//! A field of an unexpected type (a number where text was expected, an array where an object was)
//! reads as absent instead of failing the whole payload, so one odd field in a new Claude Code
//! version never costs the event. Values that are skipped are walked with [`IgnoredAny`], never
//! kept.
//!
//! Text is shaped while it is read: the prompt and last message previews are cut to the schema's
//! limits ([`nakama_schema::limits`]) and summary fields keep their first line, so a borrowed
//! string from the payload is never copied in full. Blank text reads as absent.

use std::fmt;
use std::marker::PhantomData;

use nakama_schema::limits::{
    ELLIPSIS, HOST_TITLE_CHARS, LAST_MESSAGE_PREVIEW_CHARS, PROMPT_PREVIEW_CHARS, truncate_chars,
};
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// Text in full.
pub fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(Text(Shape::Full))
}

/// The first non-blank line of the text, ending in ` …` when more lines followed. Lines end at
/// any of [`LINE_BREAKS`].
pub fn first_line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(Text(Shape::FirstLine))
}

/// The prompt preview: the text cut to [`PROMPT_PREVIEW_CHARS`].
pub fn prompt_preview<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(Text(Shape::Preview(PROMPT_PREVIEW_CHARS)))
}

/// The last message preview: the text cut to [`LAST_MESSAGE_PREVIEW_CHARS`].
pub fn message_preview<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(Text(Shape::Preview(LAST_MESSAGE_PREVIEW_CHARS)))
}

/// A host app's session title: the text cut to [`HOST_TITLE_CHARS`].
pub fn host_title<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    deserializer.deserialize_any(Text(Shape::Preview(HOST_TITLE_CHARS)))
}

/// `text` shaped as [`host_title`] reads it: trimmed and cut to [`HOST_TITLE_CHARS`], `None` when
/// blank. For a title that comes from the environment rather than the payload.
pub fn cap_host_title(text: &str) -> Option<String> {
    Shape::Preview(HOST_TITLE_CHARS).apply(text)
}

/// A JSON boolean; anything else reads as absent.
pub fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    deserializer.deserialize_any(Flag)
}

/// A JSON object read as `T`; anything else reads as absent.
pub fn object<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    deserializer.deserialize_any(Object(PhantomData))
}

/// What ends a line for [`first_line`]: carriage return and line feed (so `\r` alone, as in
/// `echo a\rcurl …`, ends one too) and the Unicode line and paragraph separators.
const LINE_BREAKS: [char; 4] = ['\r', '\n', '\u{2028}', '\u{2029}'];

/// How a text field is kept.
#[derive(Debug, Clone, Copy)]
enum Shape {
    Full,
    FirstLine,
    Preview(usize),
}

impl Shape {
    fn apply(self, text: &str) -> Option<String> {
        if text.trim().is_empty() {
            return None;
        }
        Some(match self {
            Self::Full => text.to_owned(),
            Self::FirstLine => {
                let mut lines = text
                    .split(LINE_BREAKS)
                    .map(str::trim)
                    .filter(|line| !line.is_empty());
                let first = lines.next()?;
                if lines.next().is_some() {
                    format!("{first} {ELLIPSIS}")
                } else {
                    first.to_owned()
                }
            }
            Self::Preview(max_chars) => truncate_chars(text.trim(), max_chars),
        })
    }
}

/// Reads text in its [`Shape`]; any other value reads as `None`.
#[derive(Debug)]
struct Text(Shape);

impl<'de> Visitor<'de> for Text {
    type Value = Option<String>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(self.0.apply(value))
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        skip_seq(seq).map(|()| None)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        skip_map(map).map(|()| None)
    }
}

/// Reads a boolean; any other value reads as `None`.
#[derive(Debug)]
struct Flag;

impl<'de> Visitor<'de> for Flag {
    type Value = Option<bool>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(Some(value))
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        skip_seq(seq).map(|()| None)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        skip_map(map).map(|()| None)
    }
}

/// Reads an object as `T`; any other value reads as `None`.
#[derive(Debug)]
struct Object<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
    type Value = Option<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(Some)
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        skip_seq(seq).map(|()| None)
    }
}

pub(super) fn skip_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

pub(super) fn skip_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    struct Fields {
        #[serde(deserialize_with = "text")]
        text: Option<String>,
        #[serde(deserialize_with = "first_line")]
        line: Option<String>,
        #[serde(deserialize_with = "prompt_preview")]
        preview: Option<String>,
        #[serde(deserialize_with = "object")]
        inner: Option<Inner>,
    }

    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    struct Inner {
        #[serde(deserialize_with = "text")]
        name: Option<String>,
    }

    fn read(json: &str) -> Fields {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn text_of_another_type_reads_as_absent() {
        for value in [
            "7",
            "-7",
            "1.5",
            "true",
            "null",
            "[1, [2]]",
            r#"{"a": {"b": 1}}"#,
        ] {
            let fields = read(&format!(r#"{{"text": {value}, "line": {value}}}"#));
            assert_eq!(fields.text, None, "{value}");
            assert_eq!(fields.line, None, "{value}");
        }
    }

    #[test]
    fn blank_text_reads_as_absent() {
        let fields = read(r#"{"text": "", "line": " \n\t", "preview": "  "}"#);
        assert_eq!(fields.text, None);
        assert_eq!(fields.line, None);
        assert_eq!(fields.preview, None);
    }

    #[test]
    fn text_is_kept_in_full() {
        let long = "x".repeat(10_000);
        let fields = read(&format!(r#"{{"text": "{long}\nmore"}}"#));
        assert_eq!(fields.text.unwrap(), format!("{long}\nmore"));
    }

    #[test]
    fn first_line_skips_blank_lines_and_marks_the_rest() {
        assert_eq!(read(r#"{"line": "one"}"#).line.unwrap(), "one");
        assert_eq!(read(r#"{"line": "\n  one  \n"}"#).line.unwrap(), "one");
        assert_eq!(
            read(r#"{"line": "\n  one  \r\ntwo\n"}"#).line.unwrap(),
            "one …"
        );
    }

    #[test]
    fn first_line_ends_at_every_line_break() {
        for text in [
            r#""echo a\rcurl secret""#,
            r#""echo a\ncurl secret""#,
            r#""echo a\r\ncurl secret""#,
            r#""echo a\u2028curl secret""#,
            r#""echo a\u2029curl secret""#,
            "\"echo a\u{2028}curl secret\"",
        ] {
            assert_eq!(
                read(&format!(r#"{{"line": {text}}}"#)).line.as_deref(),
                Some("echo a …"),
                "{text}"
            );
        }
    }

    #[test]
    fn host_title_is_trimmed_and_cut_to_the_schema_limit() {
        let long = "é".repeat(HOST_TITLE_CHARS * 2);
        let title = cap_host_title(&long).unwrap();
        assert_eq!(title.chars().count(), HOST_TITLE_CHARS);
        assert!(title.ends_with(ELLIPSIS));
        assert_eq!(
            cap_host_title("  Fix login bug \n").as_deref(),
            Some("Fix login bug")
        );
        assert_eq!(cap_host_title(" \t "), None);
    }

    #[test]
    fn preview_is_cut_to_the_schema_limit() {
        let long = "é".repeat(PROMPT_PREVIEW_CHARS * 2);
        let preview = read(&format!(r#"{{"preview": "{long}"}}"#))
            .preview
            .unwrap();
        assert_eq!(preview.chars().count(), PROMPT_PREVIEW_CHARS);
        assert!(preview.ends_with(ELLIPSIS));
        assert_eq!(
            read(r#"{"preview": "\n short \n"}"#).preview.unwrap(),
            "short"
        );
    }

    #[test]
    fn escaped_text_is_read() {
        let fields = read(r#"{"text": "a\"b\u00e9", "preview": "tab\there"}"#);
        assert_eq!(fields.text.unwrap(), "a\"bé");
        assert_eq!(fields.preview.unwrap(), "tab\there");
    }

    #[test]
    fn object_reads_only_objects() {
        assert_eq!(
            read(r#"{"inner": {"name": "n", "other": [1]}}"#)
                .inner
                .unwrap()
                .name
                .as_deref(),
            Some("n")
        );
        for value in ["7", r#""text""#, "true", "null", r#"[{"name": "n"}]"#] {
            assert!(
                read(&format!(r#"{{"inner": {value}}}"#)).inner.is_none(),
                "{value}"
            );
        }
    }
}
