//! The transcript line as Claude Code writes it, reduced to the fields the parser reads.
//!
//! Every field is optional and lenient: a field of an unexpected type reads as absent instead of
//! failing the line, so a change in one field costs that field, not the line. Fields the parser
//! does not need are never read, which keeps `session-owner` and `credential_org` account ids out
//! of memory beyond the JSON scan (CNV-P1, privacy).

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, de::value::MapAccessDeserializer};
use serde_json::Value;

use super::sniff::{Base64, Probe, probe};

/// One transcript line.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Line {
    #[serde(rename = "type")]
    pub kind: Text,
    pub subtype: Text,
    pub uuid: Text,
    pub timestamp: Text,
    pub session_id: Text,
    pub is_sidechain: Flag,
    pub is_meta: Flag,
    pub is_compact_summary: Flag,
    pub repeats_compact_summary: Flag,
    pub message: Lenient<Message>,
    pub origin: Lenient<Origin>,
    pub sent_at_ms: Number,
    pub permission_mode: Text,
    pub tool_use_result: Lenient<ToolUseResult>,
    pub permission_decision: Lenient<PermissionDecision>,
    pub tool_denial_kind: Text,
    pub attachment: Lenient<Attachment>,
    /// A `system` line's text, or a queued prompt's.
    pub content: Text,
    pub level: Text,
    pub compact_metadata: Lenient<CompactMetadata>,
    pub custom_title: Text,
    pub ai_title: Text,
    pub operation: Text,
}

/// A line's `message`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Message {
    pub id: Text,
    pub model: Text,
    pub content: Content,
    pub usage: Lenient<RawUsage>,
}

/// A message's `content`: a string, or content blocks.
#[derive(Debug, Default)]
pub(super) enum Content {
    #[default]
    None,
    Text(String),
    Blocks(Vec<Block>),
}

/// One content block. Flat rather than tagged, so it is read in one pass.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Block {
    #[serde(rename = "type")]
    pub kind: Text,
    pub text: Text,
    pub thinking: Text,
    pub id: Text,
    pub name: Text,
    pub input: Option<Value>,
    pub tool_use_id: Text,
    pub content: ResultContent,
    pub is_error: Flag,
    pub source: Lenient<ImageSource>,
}

/// An image block's `source`: how its data is given, its type, and the size of its data. The data
/// itself is scanned, never kept.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct ImageSource {
    #[serde(rename = "type")]
    pub kind: Text,
    pub media_type: Text,
    pub data: DataFacts,
}

/// What a string of base64 data is: its decoded size and what its header says (`sniff`). Both
/// `None` when it is not base64.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct DataFacts {
    pub bytes: Option<u64>,
    pub probe: Option<Probe>,
}

/// A line's `type` alone: what a long line is read as first, so a kind the view skips is never
/// read in full.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct KindOnly {
    #[serde(rename = "type")]
    pub kind: Text,
}

/// A tool result's `content`: a string, or blocks of which the text and an image's size are read.
/// An image's data is scanned, never kept.
#[derive(Debug, Default)]
pub(super) enum ResultContent {
    #[default]
    None,
    Text(String),
    Blocks(Vec<ResultBlock>),
}

/// One block of a tool result.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct ResultBlock {
    #[serde(rename = "type")]
    pub kind: Text,
    pub text: Text,
    pub source: Lenient<ImageSource>,
}

/// Who wrote a prompt.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Origin {
    pub kind: Text,
    pub from: Text,
    pub name: Text,
    #[serde(rename = "fromMode")]
    pub from_mode: Text,
    pub body: Text,
}

/// The fields of a tool's structured result the parser reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct ToolUseResult {
    pub agent_id: Text,
    pub is_async: Flag,
    pub background_task_id: Text,
    pub answers: Lenient<BTreeMap<String, Value>>,
}

/// Who decided a tool call.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct PermissionDecision {
    pub decision: Text,
    pub source: Text,
}

/// The fields of an `attachment` the parser reads: never an account id.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Attachment {
    #[serde(rename = "type")]
    pub kind: Text,
    pub prompt: Text,
    pub origin: Lenient<Origin>,
    pub is_meta: Flag,
}

/// A compaction's numbers.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct CompactMetadata {
    pub trigger: Text,
    pub pre_tokens: Number,
    pub post_tokens: Number,
}

/// An assistant message's `usage`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct RawUsage {
    pub input_tokens: Number,
    pub output_tokens: Number,
    pub cache_creation_input_tokens: Number,
    pub cache_read_input_tokens: Number,
    pub cache_creation: Lenient<CacheCreation>,
    pub output_tokens_details: Lenient<OutputDetails>,
    pub server_tool_use: Lenient<ServerToolUse>,
    pub service_tier: Text,
    pub speed: Text,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct CacheCreation {
    pub ephemeral_5m_input_tokens: Number,
    pub ephemeral_1h_input_tokens: Number,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct OutputDetails {
    pub thinking_tokens: Number,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct ServerToolUse {
    pub web_search_requests: Number,
    pub web_fetch_requests: Number,
}

/// A string field; any other type reads as absent.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Text(pub Option<String>);

impl Text {
    pub fn as_deref(&self) -> Option<&str> {
        self.0.as_deref()
    }

    pub fn is(&self, value: &str) -> bool {
        self.as_deref() == Some(value)
    }

    pub fn owned(&self) -> Option<String> {
        self.0.clone()
    }
}

/// A boolean field; any other type reads as false.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Flag(pub bool);

/// An integer field; any other type reads as absent.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Number(pub Option<i64>);

impl Number {
    pub fn unsigned(self) -> Option<u64> {
        self.0.and_then(|value| u64::try_from(value).ok())
    }

    pub fn count(self) -> u64 {
        self.unsigned().unwrap_or(0)
    }
}

/// An object field read as `T`; any other type, or an object `T` rejects, reads as absent.
#[derive(Debug)]
pub(super) struct Lenient<T>(pub Option<T>);

impl<T> Default for Lenient<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Lenient<T> {
    pub fn get(&self) -> Option<&T> {
        self.0.as_ref()
    }
}

/// The visitor methods that read a scalar this field does not take as its default.
macro_rules! ignore_rest {
    () => {
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Default::default())
        }
        fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
            Ok(Default::default())
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Default::default())
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Default::default())
        }
    };
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Text;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Text, E> {
                Ok(Text(Some(value.to_owned())))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Text, E> {
                Ok(Text(Some(value)))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Text, E> {
                Ok(Text(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Text, E> {
                Ok(Text(None))
            }
            ignore_rest!();
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Text, A::Error> {
                drain_seq(seq).map(|()| Text(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Text, A::Error> {
                drain_map(map).map(|()| Text(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for DataFacts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = DataFacts;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            // serde_json hands a string over borrowed, from the line or its scratch buffer: its
            // size and header are read and nothing is copied.
            fn visit_str<E: de::Error>(self, value: &str) -> Result<DataFacts, E> {
                let data = Base64::new(value);
                Ok(DataFacts {
                    bytes: data.map(|data| data.len()),
                    probe: data.as_ref().and_then(probe),
                })
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<DataFacts, E> {
                Ok(DataFacts::default())
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<DataFacts, E> {
                Ok(DataFacts::default())
            }
            ignore_rest!();
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<DataFacts, A::Error> {
                drain_seq(seq).map(|()| DataFacts::default())
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<DataFacts, A::Error> {
                drain_map(map).map(|()| DataFacts::default())
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Flag;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Flag, E> {
                Ok(Flag(value))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_none<E: de::Error>(self) -> Result<Flag, E> {
                Ok(Flag(false))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Flag, A::Error> {
                drain_seq(seq).map(|()| Flag(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Flag, A::Error> {
                drain_map(map).map(|()| Flag(false))
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Number;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Number, E> {
                Ok(Number(Some(value)))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Number, E> {
                Ok(Number(i64::try_from(value).ok()))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Number, E> {
                Ok(Number(None))
            }
            ignore_rest!();
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Number, A::Error> {
                drain_seq(seq).map(|()| Number(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Number, A::Error> {
                drain_map(map).map(|()| Number(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Lenient<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = Lenient<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Lenient<T>, A::Error> {
                // A map `T` rejects fails the line: serde cannot rewind a map half read. Every
                // `T` here takes defaults and lenient fields, so it only rejects malformed JSON.
                T::deserialize(MapAccessDeserializer::new(map)).map(|value| Lenient(Some(value)))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_none<E: de::Error>(self) -> Result<Lenient<T>, E> {
                Ok(Lenient(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Lenient<T>, A::Error> {
                drain_seq(seq).map(|()| Lenient(None))
            }
        }
        deserializer.deserialize_any(V(std::marker::PhantomData))
    }
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or content blocks")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Content, E> {
                Ok(Content::Text(value.to_owned()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Content, E> {
                Ok(Content::Text(value))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
                let mut blocks = Vec::new();
                while let Some(block) = seq.next_element::<Lenient<Block>>()? {
                    blocks.push(block.0.unwrap_or_default());
                }
                Ok(Content::Blocks(blocks))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_unit<E: de::Error>(self) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_none<E: de::Error>(self) -> Result<Content, E> {
                Ok(Content::None)
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Content, A::Error> {
                drain_map(map).map(|()| Content::None)
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for ResultContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ResultContent;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or content blocks")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<ResultContent, E> {
                Ok(ResultContent::Text(value.to_owned()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<ResultContent, E> {
                Ok(ResultContent::Text(value))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ResultContent, A::Error> {
                let mut blocks = Vec::new();
                while let Some(block) = seq.next_element::<Lenient<ResultBlock>>()? {
                    blocks.push(block.0.unwrap_or_default());
                }
                Ok(ResultContent::Blocks(blocks))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_unit<E: de::Error>(self) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_none<E: de::Error>(self) -> Result<ResultContent, E> {
                Ok(ResultContent::None)
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ResultContent, A::Error> {
                drain_map(map).map(|()| ResultContent::None)
            }
        }
        deserializer.deserialize_any(V)
    }
}

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}
