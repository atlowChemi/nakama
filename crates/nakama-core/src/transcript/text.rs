//! Reading the text Claude Code wraps around prompts, notifications and commands (CNV-P1).

use serde_json::Value;

use super::line::{KindOnly, ResultContent};

/// The first line Claude Code puts before a message from another session.
const PEER_PREFIX: &str = "Another Claude session sent a message:";
/// The start of the paragraph Claude Code puts after a message from another session.
const PEER_PARAGRAPH: &str = "\n\nThis came from another Claude session";
/// The text of an interrupt.
pub(super) const INTERRUPT_PREFIX: &str = "[Request interrupted by user";
/// The answer Desktop records for a skipped question.
pub(super) const NO_PREFERENCE: &str = "[No preference]";

/// Milliseconds since the Unix epoch for an RFC 3339 UTC time such as `2026-12-03T17:36:58.222Z`.
pub(super) fn timestamp_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let number =
        |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse::<i64>().ok() };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let rest = &text[19..];
    let (millis, zone) = match rest.strip_prefix('.') {
        Some(fraction) => {
            let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
            let mut millis = 0;
            for (position, digit) in fraction.bytes().take(digits.min(3)).enumerate() {
                millis += i64::from(digit - b'0') * [100, 10, 1][position];
            }
            (millis, &fraction[digits..])
        }
        None => (0, rest),
    };
    if zone != "Z" {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The text between `<tag>` and its closing tag. With `last`, the closing tag is the last one, for
/// a field whose text may itself hold the tag.
pub(super) fn tag<'a>(text: &'a str, name: &str, last: bool) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let rest = &text[start..];
    let end = if last {
        rest.rfind(&close)?
    } else {
        rest.find(&close)?
    };
    Some(&rest[..end])
}

/// A `<task-notification>` block.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Notification {
    pub task_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub status: Option<String>,
    pub summary: Option<String>,
    pub result: Option<String>,
    pub tokens: Option<u64>,
    pub tool_uses: Option<u64>,
    pub duration_ms: Option<u64>,
}

/// Reads a `<task-notification>` block, or `None` when `text` is not one.
pub(super) fn notification(text: &str) -> Option<Notification> {
    let body = tag(text.trim_start(), "task-notification", true)?;
    let field = |name: &str| tag(body, name, false).map(|value| value.trim().to_owned());
    let number = |name: &str| field(name).and_then(|value| value.parse().ok());
    Some(Notification {
        task_id: field("task-id"),
        tool_use_id: field("tool-use-id"),
        status: field("status"),
        summary: field("summary"),
        result: tag(body, "result", true).map(|value| value.trim().to_owned()),
        tokens: number("subagent_tokens"),
        tool_uses: number("tool_uses"),
        duration_ms: number("duration_ms"),
    })
}

/// A message from another session with Claude Code's wrapping taken off.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PeerText {
    /// The message itself.
    pub text: String,
    /// The `<cross-session-message>` envelope's attributes, when it had one.
    pub envelope: Option<Envelope>,
}

/// The attributes of a `<cross-session-message>` envelope.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Envelope {
    pub from: Option<String>,
    pub from_name: Option<String>,
    pub from_mode: Option<String>,
}

/// Takes off what Claude Code adds around a message from another session: the first line, the
/// paragraph after it, and a real peer's `<cross-session-message>` envelope. Text without them is
/// returned as it is (a queued message's raw prompt).
pub(super) fn unwrap_peer(text: &str) -> PeerText {
    let mut text = text;
    if let Some(rest) = text.strip_prefix(PEER_PREFIX) {
        text = rest.strip_prefix('\n').unwrap_or(rest);
        if let Some(end) = text.rfind(PEER_PARAGRAPH) {
            text = &text[..end];
        }
    }
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("<cross-session-message")
        && let Some(open_end) = rest.find('>')
        && let Some(body_end) = rest.rfind("</cross-session-message>")
        && body_end > open_end
    {
        let attributes = &rest[..open_end];
        let body = &rest[open_end + 1..body_end];
        return PeerText {
            text: body
                .strip_prefix('\n')
                .unwrap_or(body)
                .trim_end_matches('\n')
                .to_owned(),
            envelope: Some(Envelope {
                from: attribute(attributes, "from"),
                from_name: attribute(attributes, "from-name"),
                from_mode: attribute(attributes, "from-mode"),
            }),
        };
    }
    PeerText {
        text: text.to_owned(),
        envelope: None,
    }
}

/// An XML attribute's value, with the five standard entities decoded.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let needle = format!(" {name}=\"");
    let start = attributes.find(&needle)? + needle.len();
    let end = attributes[start..].find('"')? + start;
    Some(unescape(&attributes[start..end]))
}

fn unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A slash command line: `<command-name>/compact</command-name>…`.
pub(super) fn command(text: &str) -> Option<(String, Option<String>)> {
    if !text.trim_start().starts_with("<command-name>") {
        return None;
    }
    let name = tag(text, "command-name", false)?.trim().to_owned();
    let args = tag(text, "command-args", false)
        .map(str::trim)
        .filter(|args| !args.is_empty())
        .map(str::to_owned);
    Some((name, args))
}

/// A slash command's output line: `<local-command-stdout>…</local-command-stdout>`, or stderr.
pub(super) fn command_output(text: &str) -> Option<String> {
    let text = text.trim_start();
    let body = if text.starts_with("<local-command-stdout>") {
        tag(text, "local-command-stdout", true)?
    } else if text.starts_with("<local-command-stderr>") {
        tag(text, "local-command-stderr", true)?
    } else {
        return None;
    };
    Some(strip_ansi(body).trim().to_owned())
}

/// A shell command run in the terminal's `!` mode: `<bash-input>…</bash-input>`.
pub(super) fn shell_input(text: &str) -> Option<String> {
    if !text.trim_start().starts_with("<bash-input>") {
        return None;
    }
    Some(tag(text, "bash-input", true)?.trim().to_owned())
}

/// A `!` command's output: `<bash-stdout>…</bash-stdout>`, `<bash-stderr>…</bash-stderr>`, or
/// both, without terminal colours.
pub(super) fn shell_output(text: &str) -> Option<(Option<String>, Option<String>)> {
    let start = text.trim_start();
    if !start.starts_with("<bash-stdout>") && !start.starts_with("<bash-stderr>") {
        return None;
    }
    let part = |name: &str| {
        tag(text, name, true)
            .map(|body| strip_ansi(body).trim().to_owned())
            .filter(|body| !body.is_empty())
    };
    Some((part("bash-stdout"), part("bash-stderr")))
}

/// The most places [`trailing_line`] tries.
const MAX_LINE_STARTS: usize = 1_024;

/// The most bytes [`trailing_line`] parses in all, over every place it tries. Each try parses
/// from its start to the line's end, so without a bound a multi-megabyte corrupt line would be
/// parsed up to [`MAX_LINE_STARTS`] times over. The rightmost starts, the shortest, are tried
/// first, and the whole line a crashed writer left behind is usually one of them.
pub(super) const MAX_SCAN_BYTES: usize = 32 * 1024 * 1024;

/// Where a whole line object starts inside a line that is not valid JSON, if one runs to its end:
/// what is left when a writer crashed mid-line and the next line was appended to the fragment.
///
/// Starts are tried from the right. An object nested in the whole line is never valid on its own
/// up to the end (its parent closes after it), so the first start that parses, with a `type`, is
/// the whole line's. At most [`MAX_LINE_STARTS`] starts and [`MAX_SCAN_BYTES`] bytes in all are
/// tried; past that the line is given up.
pub(super) fn trailing_line(line: &[u8]) -> Option<usize> {
    trailing_line_within(line, MAX_SCAN_BYTES)
}

/// [`trailing_line`], parsing at most `budget` bytes in all.
pub(super) fn trailing_line_within(line: &[u8], mut budget: usize) -> Option<usize> {
    line.windows(2)
        .enumerate()
        .skip(1)
        .rev()
        .filter(|(_, pair)| *pair == b"{\"")
        .map(|(at, _)| at)
        .take(MAX_LINE_STARTS)
        .take_while(|&at| {
            let cost = line.len() - at;
            let affordable = cost <= budget;
            budget = budget.saturating_sub(cost);
            affordable
        })
        .find(|&at| {
            serde_json::from_slice::<KindOnly>(&line[at..])
                .is_ok_and(|line| line.kind.as_deref().is_some())
        })
}

/// The tag's name when `text` is one element and nothing else (`<name>…</name>`): how Claude Code
/// writes its own lines. `None` for anything else.
pub(super) fn sole_tag(text: &str) -> Option<&str> {
    let text = text.trim();
    let rest = text.strip_prefix('<')?;
    let end = rest.find('>')?;
    let name = &rest[..end];
    let valid = name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    (valid && text.ends_with(&format!("</{name}>"))).then_some(name)
}

/// `text` without terminal escape sequences (CSI, and OSC up to its terminator).
pub(super) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The decoded size of `data`, when it is standard base64 with padding: only `A`–`Z`, `a`–`z`,
/// `0`–`9`, `+` and `/`, then at most two `=`, in a length that is a multiple of four. `None`
/// otherwise, an empty string included.
pub(super) fn base64_size(data: &str) -> Option<u64> {
    let bytes = data.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let padding = bytes
        .iter()
        .rev()
        .take(2)
        .take_while(|&&b| b == b'=')
        .count();
    let body = &bytes[..bytes.len() - padding];
    if !body
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    {
        return None;
    }
    let size = bytes.len() / 4 * 3 - padding;
    u64::try_from(size).ok()
}

/// The text of a tool result's `content`: a string, or blocks whose text is joined. Images are
/// written as `[image]`.
pub(super) fn result_text(content: &ResultContent) -> Option<String> {
    match content {
        ResultContent::Text(text) => Some(text.clone()),
        ResultContent::Blocks(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| match block.kind.as_deref() {
                    Some("text") => block.text.as_deref(),
                    Some("image") => Some("[image]"),
                    _ => None,
                })
                .collect();
            Some(parts.join("\n"))
        }
        ResultContent::None => None,
    }
}

/// Cuts every string in `value` to at most `max` characters, and says whether any was cut.
pub(super) fn cut_strings(value: &mut Value, max: usize) -> bool {
    match value {
        Value::String(text) => {
            let (cut_text, was_cut) = cut(std::mem::take(text), max);
            *text = cut_text;
            was_cut
        }
        Value::Array(values) => values
            .iter_mut()
            .fold(false, |any, value| cut_strings(value, max) | any),
        Value::Object(map) => map
            .values_mut()
            .fold(false, |any, value| cut_strings(value, max) | any),
        _ => false,
    }
}

/// `text` cut to at most `max` characters, and whether it was cut.
pub(super) fn cut(mut text: String, max: usize) -> (String, bool) {
    match text.char_indices().nth(max) {
        Some((end, _)) => {
            text.truncate(end);
            (text, true)
        }
        None => (text, false),
    }
}

/// A kind name for the counters: the agent's own short identifier, never free text.
pub(super) fn kind_name(parts: &[Option<&str>]) -> String {
    let name = parts
        .iter()
        .flatten()
        .map(|part| {
            if part.is_empty()
                || part.len() > 40
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                "?"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join(":");
    if name.is_empty() {
        "?".to_owned()
    } else {
        name
    }
}
