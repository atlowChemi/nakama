//! The JSON Schema generated from the wire types (PRD 02 FR-6 and FR-7).
//!
//! The schema is derived with `schemars` from the Rust types, which stay the single source of
//! truth. It checks structure only: types, required fields, and tag and enum values. It has no
//! length, count or size keyword (spec question Q30); the only size check is the framed line cap
//! ([`crate::limits::MAX_LINE_BYTES`]).
//!
//! Unknown properties are allowed (no `additionalProperties: false`), so a newer producer can add
//! an optional field without breaking an older app. Unknown tag and enum values are rejected.

use serde_json::Value;

use crate::batch::Batch;
use crate::request::Response;

/// The JSON Schema (draft 2020-12) for one [`Batch`], the content of one framed line.
///
/// Every type a batch contains is under `$defs`. Tagged enums, such as the event body tagged by
/// `kind`, are a `oneOf` with one branch per tag value. The schema version is a plain integer
/// here; which versions are accepted is checked by [`crate::validate_batch`] (PRD 02 FR-10).
///
/// Unknown properties are allowed; unknown tag and enum values are not. Descriptions come from the
/// doc comments, with rustdoc links such as ``[`crate::limits::MAX_LINE_BYTES`]`` written as plain
/// code (`` `MAX_LINE_BYTES` ``).
#[must_use]
pub fn batch_schema() -> Value {
    let mut schema = schemars::schema_for!(Batch).to_value();
    strip_doc_links(&mut schema);
    schema
}

/// The JSON Schema (draft 2020-12) for one [`Response`], the line the app writes back for a
/// request ([`crate::request`]), with the same rules as [`batch_schema`].
///
/// For producers in other languages. Rust producers read responses with
/// [`crate::framing::decode_response`], which deserializes with serde (the same structure rules)
/// and checks the schema version, without compiling a validator in a short-lived process.
#[must_use]
pub fn response_schema() -> Value {
    let mut schema = schemars::schema_for!(Response).to_value();
    strip_doc_links(&mut schema);
    schema
}

/// Rewrites rustdoc links in every `description` under `value` as plain code.
fn strip_doc_links(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                match child {
                    Value::String(text) if key == "description" => *text = plain_code(text),
                    _ => strip_doc_links(child),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip_doc_links),
        _ => {}
    }
}

/// ``[`crate::limits::MAX_LINE_BYTES`]`` becomes `` `MAX_LINE_BYTES` ``; other text is unchanged.
///
/// Also used on the generated TypeScript (`pnpm codegen`), so its doc comments read the same.
#[must_use]
pub fn plain_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[`") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("`]") {
            Some(end) if !after[..end].contains('`') => {
                let path = &after[..end];
                let name = path.rsplit("::").next().unwrap_or(path);
                out.push('`');
                out.push_str(name);
                out.push('`');
                rest = &after[end + 2..];
            }
            _ => {
                out.push_str("[`");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_links_become_plain_code() {
        assert_eq!(plain_code("One [`Batch`]."), "One `Batch`.");
        assert_eq!(
            plain_code("cut to [`crate::limits::PROMPT_PREVIEW_CHARS`] ([`crate::framing`])"),
            "cut to `PROMPT_PREVIEW_CHARS` (`framing`)"
        );
        assert_eq!(
            plain_code("plain `code` and [brackets]"),
            "plain `code` and [brackets]"
        );
        assert_eq!(plain_code("open [`never closed"), "open [`never closed");
    }

    #[test]
    fn no_description_has_a_doc_link() {
        for schema in [batch_schema(), response_schema()] {
            let schema = schema.to_string();
            assert!(!schema.contains("[`"), "{schema}");
        }
    }
}
