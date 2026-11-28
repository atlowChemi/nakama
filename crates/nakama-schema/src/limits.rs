//! Size limits for messages on the wire.
//!
//! Lengths are counted in Unicode scalar values (`char`s), as JSON Schema's `maxLength` counts
//! them. Producers truncate with [`truncate_chars`] before sending; the backend enforces the limits
//! when it validates against the generated schema (SCH-2), and caps each line at
//! [`MAX_LINE_BYTES`] before parsing it.

/// Maximum length of a preview: the prompt preview, the last assistant message, an error.
pub const MAX_PREVIEW_CHARS: usize = 500;

/// Maximum length of a session title.
pub const MAX_TITLE_CHARS: usize = 200;

/// Maximum length of a one-line tool summary (the first line of a command, a file path).
pub const MAX_SUMMARY_CHARS: usize = 200;

/// Maximum length of a tool name.
pub const MAX_TOOL_NAME_CHARS: usize = 200;

/// Maximum length of a question the agent asks.
pub const MAX_QUESTION_CHARS: usize = 1_000;

/// Maximum number of options offered with a question.
pub const MAX_OPTIONS: usize = 10;

/// Maximum length of an option's label.
pub const MAX_OPTION_LABEL_CHARS: usize = 200;

/// Maximum length of an option's description.
pub const MAX_OPTION_DESCRIPTION_CHARS: usize = 500;

/// Maximum number of steps in a plan.
pub const MAX_PLAN_STEPS: usize = 50;

/// Maximum length of one plan step.
pub const MAX_PLAN_STEP_CHARS: usize = 200;

/// Maximum length of an identifier: event id, session id, tool use id, prompt id, agent id.
pub const MAX_ID_CHARS: usize = 256;

/// Maximum length of a short label: permission mode, effort, end reason, agent or process name.
pub const MAX_LABEL_CHARS: usize = 100;

/// Maximum length of a filesystem path (working directory, transcript, inbox socket).
pub const MAX_PATH_CHARS: usize = 1_024;

/// Maximum number of messages in one batch.
pub const MAX_BATCH_MESSAGES: usize = 100;

/// Maximum size of one framed line (one batch), in bytes, newline excluded.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

/// Marker appended by [`truncate_chars`] when it shortens a string.
pub const ELLIPSIS: char = '…';

/// Shortens `text` to at most `max_chars` characters, ending in [`ELLIPSIS`] when it was cut.
///
/// Text that already fits is returned unchanged. Cuts fall on character boundaries, never inside
/// a multi-byte character.
#[must_use]
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().nth(max_chars).is_none() {
        return text.to_owned();
    }
    // Keep `max_chars - 1` characters and the ellipsis.
    let Some(kept) = max_chars.checked_sub(1) else {
        return String::new();
    };
    let end = text
        .char_indices()
        .nth(kept)
        .map_or(text.len(), |(index, _)| index);
    let mut cut = String::with_capacity(end + ELLIPSIS.len_utf8());
    cut.push_str(&text[..end]);
    cut.push(ELLIPSIS);
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_unchanged() {
        assert_eq!(truncate_chars("hello", 5), "hello");
        assert_eq!(truncate_chars("", 5), "");
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let cut = truncate_chars("hello world", 5);
        assert_eq!(cut, "hell…");
        assert_eq!(cut.chars().count(), 5);
    }

    #[test]
    fn cuts_on_character_boundaries() {
        let cut = truncate_chars("ééééé", 3);
        assert_eq!(cut, "éé…");
    }

    #[test]
    fn zero_limit_gives_empty_text() {
        assert_eq!(truncate_chars("hello", 0), "");
    }
}
