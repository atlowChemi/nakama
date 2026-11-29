//! Claude Code's files must be strict JSON (Q37): JSONC is refused with its own error, and the
//! parser accepts exactly what `serde_json` (like `JSON.parse`) accepts.

use crate::installer::json_edit::{Dialect, Document, ParseErrorKind};

fn refuse(text: &str) -> (ParseErrorKind, usize, usize, bool) {
    let error = Document::parse(text, Dialect::Json).expect_err(text);
    assert!(
        serde_json::from_str::<serde_json::Value>(text).is_err(),
        "serde_json accepts {text:?}"
    );
    (error.kind, error.line, error.column, error.is_jsonc())
}

#[test]
fn comments_and_trailing_commas_are_refused_as_jsonc() {
    use ParseErrorKind::{Comment, TrailingComma};
    let cases = [
        ("{\n  // mine\n  \"a\": 1\n}", (Comment, 2, 3)),
        ("{\"a\": 1 /* c */}", (Comment, 1, 9)),
        ("{\"a\": 1}\n// end\n", (Comment, 2, 1)),
        ("{\"a\": 1,}", (TrailingComma, 1, 9)),
        ("{\n  \"a\": [1, 2,\n  ]\n}", (TrailingComma, 3, 3)),
        ("{\"é\": [\"—\",]}", (TrailingComma, 1, 12)),
    ];
    for (text, (kind, line, column)) in cases {
        assert_eq!(refuse(text), (kind, line, column, true), "{text:?}");
    }
}

#[test]
fn broken_json_is_refused_as_not_jsonc() {
    use ParseErrorKind::{
        ByteOrderMark, ControlCharacter, InvalidEscape, InvalidLiteral, InvalidNumber,
        NumberOutOfRange, TrailingContent, UnexpectedCharacter, UnexpectedEnd,
    };
    let cases = [
        ("\u{feff}{}", ByteOrderMark),
        ("", UnexpectedEnd),
        ("   ", UnexpectedEnd),
        ("{", UnexpectedEnd),
        ("{\"a\": 1", UnexpectedEnd),
        ("{\"a\"", UnexpectedEnd),
        ("\"abc", UnexpectedEnd),
        ("{\"a\": 1,", UnexpectedEnd),
        ("{\"a\" 1}", UnexpectedCharacter),
        ("{'a': 1}", UnexpectedCharacter),
        ("{a: 1}", UnexpectedCharacter),
        ("[1 2]", UnexpectedCharacter),
        ("[01]", UnexpectedCharacter),
        ("[,1]", UnexpectedCharacter),
        ("{,}", UnexpectedCharacter),
        ("[NaN]", UnexpectedCharacter),
        ("[+1]", UnexpectedCharacter),
        ("[1.]", InvalidNumber),
        ("[-]", InvalidNumber),
        ("[1e]", InvalidNumber),
        ("[.5]", UnexpectedCharacter),
        ("[tru]", InvalidLiteral),
        ("[True]", UnexpectedCharacter),
        ("[\"\\x\"]", InvalidEscape),
        ("[\"\\u12g4\"]", InvalidEscape),
        ("[\"a\nb\"]", ControlCharacter),
        ("[\"a\tb\"]", ControlCharacter),
        ("{} {}", TrailingContent),
        ("{}x", TrailingContent),
        ("/", UnexpectedCharacter),
        ("[1e400]", NumberOutOfRange),
        ("{\"a\": -1.5E309}", NumberOutOfRange),
    ];
    for (text, kind) in cases {
        let (got, _, _, jsonc) = refuse(text);
        assert_eq!((got, jsonc), (kind, false), "{text:?}");
    }
}

#[test]
fn errors_say_where_and_why() {
    let error = Document::parse("{\n  \"a\": 1, // x\n}", Dialect::Json).unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 2, column 11: a comment, which strict JSON does not allow"
    );
    assert_eq!(error.offset, 12);
}

#[test]
fn valid_json_is_accepted_like_serde_json() {
    let cases = [
        "{}",
        "[]",
        "0",
        "\"s\"",
        "null",
        " \r\n\t{ } \n",
        "[-0, 1.5e+3, 2E-2, 10, -12.25e7]",
        "{\"\": {\"\": []}}",
        "[\"\\\"\\\\\\/\\b\\f\\n\\r\\t\\u0041\\ud83d\\ude00\"]",
        "{\"a\":true,\"b\":false,\"c\":null}",
        "[\"é — ✓ 😀\"]",
        "[1e-400, 1.7976931348623157e308, 18446744073709551616]",
    ];
    for text in cases {
        assert!(
            serde_json::from_str::<serde_json::Value>(text).is_ok(),
            "{text}"
        );
        let parsed = Document::parse(text, Dialect::Json).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert_eq!(parsed.as_str(), text);
    }
}

/// A number made of 400 digits is out of range as well, and the error points at its start.
#[test]
fn long_integers_out_of_range_are_refused() {
    let text = format!("{{\"n\": 1{}}}", "0".repeat(400));
    let (kind, line, column, jsonc) = refuse(&text);
    assert_eq!(
        (kind, line, column, jsonc),
        (ParseErrorKind::NumberOutOfRange, 1, 7, false)
    );
}
