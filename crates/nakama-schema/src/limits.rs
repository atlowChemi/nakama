//! Sizes on the wire.
//!
//! Nothing is rejected because a field is long (spec question Q30): validation checks structure,
//! not length, and the UI truncates for display. Fields the user may act on (a question and its
//! options, plan steps, a custom title, tool summaries, a permission request) travel in full.
//!
//! Five things are sized here:
//!
//! - The two preview fields and a host app's session titles ([`HOST_TITLE_CHARS`]), which the
//!   helper cuts with [`truncate_chars`] to keep events small. The full prompt and message are in
//!   the transcript, which the conversation view reads in place.
//! - How many folders a `tool.started` names ([`TOOL_FOLDERS`]): a count, not a length.
//! - [`MAX_LINE_BYTES`], a single generous cap on one framed line that protects the backend's
//!   memory.
//! - A rejected request's message ([`REJECTION_MESSAGE_CHARS`]), which the app writes back to the
//!   producer and which can quote the rejected values.
//! - How long the app waits to answer a request ([`MAX_REQUEST_WAIT_MS`]), which is how long a
//!   permission request may be held.

/// Length the helper cuts `turn.started`'s prompt preview to, in characters. The helper cuts
/// this; the full text is in the transcript.
pub const PROMPT_PREVIEW_CHARS: usize = 500;

/// Length the helper cuts `turn.finished`'s last message preview to, in characters. The helper
/// cuts this; the full text is in the transcript.
pub const LAST_MESSAGE_PREVIEW_CHARS: usize = 500;

/// Length the helper cuts a host app's session title to, in characters: the envelope's
/// `host_title` and a started session's title. These come from the environment and from a tool's
/// input, so the helper bounds them like the previews; a custom `session_title` travels in full.
pub const HOST_TITLE_CHARS: usize = 200;

/// How many folders one `tool.started` names at most ([`crate::ToolStarted::folders`]). The
/// helper keeps the first ones its input names, and the backend reads no more than these.
pub const TOOL_FOLDERS: usize = 8;

/// Length the app cuts a rejected request's message to, in characters
/// ([`crate::Rejection::message`]). The message can quote the rejected values, which may be long.
pub const REJECTION_MESSAGE_CHARS: usize = 1000;

/// The longest the app waits to answer a request, in milliseconds: a request's
/// [`timeout_ms`](crate::Request::timeout_ms) is clamped to it, so no producer holds a connection
/// and a pending answer longer.
///
/// It is the installer's `PermissionRequest` hook timeout
/// ([`crate::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`], one day): a permission request is held
/// until the user answers (spec question Q82), and Claude Code, which also ends the hold when the
/// user answers in the session, is what bounds it. So the app never ends a hold before Claude
/// Code would.
pub const MAX_REQUEST_WAIT_MS: u32 = crate::hooks::PERMISSION_REQUEST_TIMEOUT_SECS * 1000;

/// Maximum size of one framed line (one batch or one response), in bytes, newline excluded.
///
/// Memory protection only, far above any real batch. A longer line is rejected without being
/// parsed, and the backend logs it loudly (ING-3); it is never dropped silently.
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Marker appended by [`truncate_chars`] when it shortens a string.
pub const ELLIPSIS: char = '…';

/// Shortens `text` to at most `max_chars` characters (Unicode scalar values), ending in
/// [`ELLIPSIS`] when it was cut.
///
/// Text that already fits is returned unchanged. Cuts fall on character boundaries, never inside
/// a multi-byte character. Used only for the preview fields.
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
