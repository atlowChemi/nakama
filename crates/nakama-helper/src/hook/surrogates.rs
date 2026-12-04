//! Replaces lone UTF-16 surrogate escapes in JSON text with `\ufffd`.
//!
//! JavaScript's `JSON.stringify` writes a lone surrogate as `\ud83d` when text is sliced in the
//! middle of an emoji. `serde_json` rejects that escape when it reads the string into a `str`,
//! which would fail the whole payload and lose its event over one character. Before parsing, each
//! lone surrogate escape (a high surrogate not followed by a low one, or a low surrogate alone) is
//! overwritten in place with `\ufffd`, the replacement character. Both are six bytes, so nothing
//! else moves. Valid pairs and all other bytes are left unchanged.
//!
//! A backslash only appears inside strings in valid JSON, so no other JSON state is needed.

/// What a lone surrogate escape is replaced with.
const REPLACEMENT: &[u8; 6] = br"\ufffd";

/// Overwrites every lone surrogate escape in `json` with [`REPLACEMENT`] (see the module docs).
/// Returns whether it replaced any: the text is then no longer quite what was sent.
pub fn replace_lone_surrogates(json: &mut [u8]) -> bool {
    let mut replaced = false;
    let mut at = 0;
    while let Some(offset) = json[at..].iter().position(|&byte| byte == b'\\') {
        at += offset;
        match escape(&json[at..]) {
            Escape::Keep(len) => at += len,
            Escape::Lone => {
                json[at..at + REPLACEMENT.len()].copy_from_slice(REPLACEMENT);
                at += REPLACEMENT.len();
                replaced = true;
            }
        }
    }
    replaced
}

/// What to do with the escape at the start of a slice.
#[derive(Debug, PartialEq, Eq)]
enum Escape {
    /// Copy this many bytes unchanged.
    Keep(usize),
    /// A lone surrogate: replace its six bytes.
    Lone,
}

/// Judges the escape at the start of `bytes`, which begins with a backslash.
fn escape(bytes: &[u8]) -> Escape {
    match bytes.get(1) {
        Some(b'u') => {}
        // `\\`, `\"`, `\n`, …: kept as a pair, so an escaped backslash is never read as the
        // start of another escape. Invalid or cut-off escapes are left for the parser to reject.
        Some(_) => return Escape::Keep(2),
        None => return Escape::Keep(1),
    }
    match unit(bytes) {
        // Not four hex digits: left for the parser to reject.
        None => Escape::Keep(2),
        Some(0xD800..=0xDBFF) => match unit(&bytes[6..]) {
            Some(0xDC00..=0xDFFF) => Escape::Keep(12),
            _ => Escape::Lone,
        },
        Some(0xDC00..=0xDFFF) => Escape::Lone,
        Some(_) => Escape::Keep(6),
    }
}

/// The code unit of a complete `\uXXXX` escape at the start of `bytes`.
fn unit(bytes: &[u8]) -> Option<u16> {
    if !bytes.starts_with(br"\u") {
        return None;
    }
    let hex = bytes.get(2..6)?;
    if !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `input` with its lone surrogates replaced; whether any were is checked against the text.
    fn fixed(input: &[u8]) -> String {
        let mut bytes = input.to_vec();
        let replaced = replace_lone_surrogates(&mut bytes);
        assert_eq!(
            replaced,
            bytes != input,
            "{}",
            String::from_utf8_lossy(input)
        );
        String::from_utf8(bytes).unwrap()
    }

    fn assert_fixed(input: &str, expected: &str) {
        assert_eq!(fixed(input.as_bytes()), expected, "{input}");
    }

    #[test]
    fn lone_surrogates_are_replaced() {
        assert_fixed(r#""ok \ud83d""#, r#""ok \ufffd""#);
        assert_fixed(r#""\uDE00 end""#, r#""\ufffd end""#);
        assert_fixed(r#""\ud83d\ud83d\ude00""#, r#""\ufffd\ud83d\ude00""#);
        assert_fixed(r#""\ud83d\n""#, r#""\ufffd\n""#);
        assert_fixed(r#""\ud83d\u0041""#, r#""\ufffd\u0041""#);
        assert_fixed(r"\ud83d", r"\ufffd");
        assert_fixed(r#""\udc00\udc00""#, r#""\ufffd\ufffd""#);
    }

    #[test]
    fn everything_else_passes_through() {
        for text in [
            r#"{"a": "plain", "b": [1, 2.5, true, null]}"#,
            r#""\ud83d\ude00 pair""#,
            r#""\\ud83d is escaped text""#,
            r#""\\\ud83d\ude00""#,
            r#""\u00e9\n\t\"\/""#,
            r#""\x invalid""#,
            r#""\u12""#,
            r"\u",
            r"\",
            "é 😀 multibyte",
            "",
        ] {
            assert_fixed(text, text);
        }
    }

    #[test]
    fn a_fixed_payload_parses() {
        let json = fixed(br#"{"message": "ok \ud83d", "other": "\udc00"}"#);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["message"], "ok \u{fffd}");
        assert_eq!(value["other"], "\u{fffd}");
    }
}
