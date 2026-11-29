//! A strict JSON parser (RFC 8259) that records the byte range of every value and member.
//!
//! It validates as it goes, so a file it accepts is one `JSON.parse` accepts too, and it says why a
//! file is refused. Comments and trailing commas get their own error kinds (spec question Q37): a
//! JSONC dialect, later, accepts them in [`Parser::trivia`] and in the trailing-comma checks, and
//! leaves the tree as it is.

use std::fmt;

/// Containers nested deeper than this are refused, so a hostile file cannot overflow the stack.
/// The same limit as `serde_json`, so every file the editor accepts can also be read.
pub(crate) const MAX_DEPTH: usize = 127;

/// A value and where it sits in the text: `start..end` covers the value exactly, no whitespace.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub(crate) enum Kind {
    Object(Vec<Member>),
    Array(Vec<Node>),
    /// A string, number, `true`, `false` or `null`, kept as written.
    Scalar,
}

/// An object member: its decoded key, where the key's literal starts and ends, and its value.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub key: String,
    /// The key holds a lone surrogate escape, which `key` shows as U+FFFD. Such a key never
    /// matches a path step, so it cannot collide with a real U+FFFD key.
    pub lossy: bool,
    pub key_start: usize,
    pub key_end: usize,
    pub value: Node,
}

impl Node {
    /// Each child's span: a member from its key to the end of its value, an element as itself.
    pub fn child_spans(&self) -> Vec<(usize, usize)> {
        match &self.kind {
            Kind::Object(members) => members.iter().map(|m| (m.key_start, m.value.end)).collect(),
            Kind::Array(elements) => elements.iter().map(|e| (e.start, e.end)).collect(),
            Kind::Scalar => Vec::new(),
        }
    }

    pub fn is_container(&self) -> bool {
        !matches!(self.kind, Kind::Scalar)
    }
}

/// Why a file was refused, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    /// Byte offset of the problem.
    pub offset: usize,
    /// 1-based line of the problem.
    pub line: usize,
    /// 1-based column of the problem, in characters.
    pub column: usize,
}

/// The kinds of [`ParseError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseErrorKind {
    /// A `//` or `/* */` comment: valid JSONC, not JSON.
    Comment,
    /// A comma before `}` or `]`: valid JSONC, not JSON.
    TrailingComma,
    /// A UTF-8 byte order mark before the value, which `JSON.parse` refuses.
    ByteOrderMark,
    UnexpectedEnd,
    UnexpectedCharacter,
    InvalidNumber,
    InvalidLiteral,
    InvalidEscape,
    /// A raw control character (below U+0020) inside a string.
    ControlCharacter,
    /// More text after the top-level value.
    TrailingContent,
    /// A number too large for a 64-bit float (`1e400`), which `serde_json` cannot read.
    NumberOutOfRange,
    /// Containers nested deeper than 127 levels, `serde_json`'s limit.
    TooDeep,
}

impl ParseError {
    fn new(text: &str, kind: ParseErrorKind, offset: usize) -> Self {
        let before = &text.as_bytes()[..offset];
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let line = before.split(|&b| b == b'\n').count();
        let column = String::from_utf8_lossy(&before[line_start..])
            .chars()
            .count()
            + 1;
        Self {
            kind,
            offset,
            line,
            column,
        }
    }

    /// Whether the file is JSONC (comments or trailing commas) rather than broken JSON. Claude
    /// Code's files must be strict JSON, so Connect refuses these with a message of their own (Q37).
    #[must_use]
    pub fn is_jsonc(&self) -> bool {
        matches!(
            self.kind,
            ParseErrorKind::Comment | ParseErrorKind::TrailingComma
        )
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.kind {
            ParseErrorKind::Comment => "a comment, which strict JSON does not allow",
            ParseErrorKind::TrailingComma => "a trailing comma, which strict JSON does not allow",
            ParseErrorKind::ByteOrderMark => "a byte order mark, which JSON does not allow",
            ParseErrorKind::UnexpectedEnd => "the file ends in the middle of a value",
            ParseErrorKind::UnexpectedCharacter => "an unexpected character",
            ParseErrorKind::InvalidNumber => "an invalid number",
            ParseErrorKind::NumberOutOfRange => "a number too large to read",
            ParseErrorKind::InvalidLiteral => "an invalid literal",
            ParseErrorKind::InvalidEscape => "an invalid escape in a string",
            ParseErrorKind::ControlCharacter => "a raw control character in a string",
            ParseErrorKind::TrailingContent => "more text after the JSON value",
            ParseErrorKind::TooDeep => "containers nested too deeply",
        };
        write!(f, "line {}, column {}: {what}", self.line, self.column)
    }
}

impl std::error::Error for ParseError {}

/// Parses `text` as one strict JSON value with optional surrounding whitespace.
pub(crate) fn parse(text: &str) -> Result<Node, ParseError> {
    let mut parser = Parser {
        text,
        b: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    parser
        .document()
        .map_err(|(kind, offset)| ParseError::new(text, kind, offset))
}

type Fail = (ParseErrorKind, usize);

struct Parser<'a> {
    text: &'a str,
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn document(&mut self) -> Result<Node, Fail> {
        if self.text.starts_with('\u{feff}') {
            return Err((ParseErrorKind::ByteOrderMark, 0));
        }
        self.trivia()?;
        let node = self.value()?;
        self.trivia()?;
        if self.i < self.b.len() {
            return Err(self.fail(ParseErrorKind::TrailingContent));
        }
        Ok(node)
    }

    fn fail(&self, kind: ParseErrorKind) -> Fail {
        (kind, self.i)
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    /// Skips whitespace. The one place a JSONC dialect would also skip comments.
    fn trivia(&mut self) -> Result<(), Fail> {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\n' | b'\r' => self.i += 1,
                b'/' if matches!(self.b.get(self.i + 1), Some(b'/' | b'*')) => {
                    return Err(self.fail(ParseErrorKind::Comment));
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn value(&mut self) -> Result<Node, Fail> {
        let start = self.i;
        let kind = match self.peek() {
            Some(b'{') => self.object()?,
            Some(b'[') => self.array()?,
            Some(b'"') => {
                self.string()?;
                Kind::Scalar
            }
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                Kind::Scalar
            }
            Some(b't' | b'f' | b'n') => {
                self.literal()?;
                Kind::Scalar
            }
            Some(_) => return Err(self.fail(ParseErrorKind::UnexpectedCharacter)),
            None => return Err(self.fail(ParseErrorKind::UnexpectedEnd)),
        };
        Ok(Node {
            start,
            end: self.i,
            kind,
        })
    }

    fn enter(&mut self) -> Result<(), Fail> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.fail(ParseErrorKind::TooDeep));
        }
        self.i += 1;
        Ok(())
    }

    /// After a `,`: refuses a trailing comma (`close` right after it) and the end of the text.
    fn after_comma(&mut self, close: u8) -> Result<(), Fail> {
        self.trivia()?;
        match self.peek() {
            Some(b) if b == close => Err(self.fail(ParseErrorKind::TrailingComma)),
            None => Err(self.fail(ParseErrorKind::UnexpectedEnd)),
            _ => Ok(()),
        }
    }

    /// After a child: `,` (returns true) or the closing bracket (returns false).
    fn separator(&mut self, close: u8) -> Result<bool, Fail> {
        self.trivia()?;
        match self.peek() {
            Some(b',') => {
                self.i += 1;
                Ok(true)
            }
            Some(b) if b == close => {
                self.i += 1;
                self.depth -= 1;
                Ok(false)
            }
            Some(_) => Err(self.fail(ParseErrorKind::UnexpectedCharacter)),
            None => Err(self.fail(ParseErrorKind::UnexpectedEnd)),
        }
    }

    fn object(&mut self) -> Result<Kind, Fail> {
        self.enter()?;
        let mut members = Vec::new();
        self.trivia()?;
        if self.peek() == Some(b'}') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Kind::Object(members));
        }
        loop {
            if self.peek() != Some(b'"') {
                return Err(self.fail(match self.peek() {
                    None => ParseErrorKind::UnexpectedEnd,
                    Some(_) => ParseErrorKind::UnexpectedCharacter,
                }));
            }
            let key_start = self.i;
            self.string()?;
            let key_end = self.i;
            let (key, lossy) = decode_string(&self.text[key_start + 1..key_end - 1]);
            self.trivia()?;
            if self.peek() != Some(b':') {
                return Err(self.fail(if self.peek().is_none() {
                    ParseErrorKind::UnexpectedEnd
                } else {
                    ParseErrorKind::UnexpectedCharacter
                }));
            }
            self.i += 1;
            self.trivia()?;
            let value = self.value()?;
            members.push(Member {
                key,
                lossy,
                key_start,
                key_end,
                value,
            });
            if !self.separator(b'}')? {
                return Ok(Kind::Object(members));
            }
            self.after_comma(b'}')?;
        }
    }

    fn array(&mut self) -> Result<Kind, Fail> {
        self.enter()?;
        let mut elements = Vec::new();
        self.trivia()?;
        if self.peek() == Some(b']') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Kind::Array(elements));
        }
        loop {
            elements.push(self.value()?);
            if !self.separator(b']')? {
                return Ok(Kind::Array(elements));
            }
            self.after_comma(b']')?;
        }
    }

    fn string(&mut self) -> Result<(), Fail> {
        self.i += 1;
        loop {
            match self.peek() {
                None => return Err(self.fail(ParseErrorKind::UnexpectedEnd)),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    self.i += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.i += 1;
                        }
                        Some(b'u') => {
                            let hex = self.b.get(self.i + 1..self.i + 5);
                            if !hex.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) {
                                return Err(self.fail(ParseErrorKind::InvalidEscape));
                            }
                            self.i += 5;
                        }
                        None => return Err(self.fail(ParseErrorKind::UnexpectedEnd)),
                        Some(_) => return Err(self.fail(ParseErrorKind::InvalidEscape)),
                    }
                }
                Some(0..0x20) => return Err(self.fail(ParseErrorKind::ControlCharacter)),
                Some(_) => self.i += 1,
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.i += 1;
        }
        self.i - start
    }

    fn number(&mut self) -> Result<(), Fail> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.fail(ParseErrorKind::InvalidNumber)),
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if self.digits() == 0 {
                return Err(self.fail(ParseErrorKind::InvalidNumber));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                return Err(self.fail(ParseErrorKind::InvalidNumber));
            }
        }
        // `serde_json` reads every number as an integer or a finite `f64`.
        if self.text[start..self.i]
            .parse::<f64>()
            .map_or(true, f64::is_infinite)
        {
            return Err((ParseErrorKind::NumberOutOfRange, start));
        }
        Ok(())
    }

    fn literal(&mut self) -> Result<(), Fail> {
        let rest = &self.text[self.i..];
        let len = ["true", "false", "null"]
            .into_iter()
            .find(|word| rest.starts_with(word))
            .map(str::len)
            .ok_or_else(|| self.fail(ParseErrorKind::InvalidLiteral))?;
        self.i += len;
        Ok(())
    }
}

/// Decodes the inside of a string literal the parser has already validated. A lone surrogate
/// escape, which `JSON.parse` keeps but Rust strings cannot hold, becomes U+FFFD, and the second
/// value says the result is lossy.
pub(crate) fn decode_string(inner: &str) -> (String, bool) {
    let mut lossy = false;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let unit = hex4(&mut chars);
                if (0xD800..0xDC00).contains(&unit) {
                    let mut ahead = chars.clone();
                    if ahead.next() == Some('\\') && ahead.next() == Some('u') {
                        let low = hex4(&mut ahead);
                        if (0xDC00..0xE000).contains(&low) {
                            chars = ahead;
                            let code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            continue;
                        }
                    }
                }
                out.push(char::from_u32(unit).unwrap_or_else(|| {
                    lossy = true;
                    '\u{fffd}'
                }));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    (out, lossy)
}

fn hex4(chars: &mut std::str::Chars<'_>) -> u32 {
    (0..4).fold(0, |acc, _| {
        acc * 16 + chars.next().and_then(|c| c.to_digit(16)).unwrap_or(0)
    })
}
