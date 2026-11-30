/**
 * Whitespace around injected blocks: JavaScript's `\s` (which has U+FEFF) and U+0085, so Home
 * agrees with the helper (Unicode white space and U+FEFF; `is_space` in `hook/lenient.rs`).
 */
const SPACE = String.raw`[\s\u0085]`;

/** Whether `char` is whitespace around injected blocks ({@link SPACE}). */
const IS_SPACE = new RegExp(String.raw`^${SPACE}$`);

/**
 * The name of an injected block's tag: `[a-z0-9_-]` with a `-` or `_`, as every harness tag
 * (`system-reminder`, `command-name`, `ide_selection`) and no HTML element (`<b>`, `<br>`).
 * Written so that each character can match only one way: up to the first `-` or `_`, then the
 * rest. The ambiguous `[a-z0-9_-]*[_-][a-z0-9_-]*` backtracks in quadratic time on a long run of
 * dashes.
 */
const TAG = String.raw`[a-z0-9]*[_-][a-z0-9_-]*`;

/** A leading injected block, such as `<system-reminder>…</system-reminder>`, to its first closing tag. */
const LEADING_BLOCK = new RegExp(String.raw`^${SPACE}*<(${TAG})>[\s\S]*?<\/\1>`);

/** An injected block's opening tag at the start, whatever follows it. */
const LEADING_OPEN_TAG = new RegExp(String.raw`^${SPACE}*<${TAG}>`);

const LEADING_SPACE = new RegExp(String.raw`^${SPACE}+`);

/**
 * How long the helper cuts a prompt preview, ending in {@link ELLIPSIS}
 * (`nakama_schema::limits::PROMPT_PREVIEW_CHARS`, in characters).
 */
const PROMPT_PREVIEW_CHARS = 500;
const ELLIPSIS = '…';

/**
 * How much of a preview is read, in characters. The helper sends at most
 * {@link PROMPT_PREVIEW_CHARS}, but the backend does not enforce it, so a longer stored preview is
 * cut here before any pattern runs on it: a title shows far less than this anyway.
 */
const READ_CHARS = 1_000;

/** Whether the helper cut `preview` to its limit: that many characters, ending in an ellipsis. */
function wasCut(preview: string): boolean {
  // A character is one or two UTF-16 code units: check that cheaply before counting characters.
  if (preview.length < PROMPT_PREVIEW_CHARS || preview.length > PROMPT_PREVIEW_CHARS * 2) {
    return false;
  }
  return preview.endsWith(ELLIPSIS) && Array.from(preview).length === PROMPT_PREVIEW_CHARS;
}

/** The first {@link READ_CHARS} characters of `text`, never splitting a surrogate pair. */
function head(text: string): string {
  if (text.length <= READ_CHARS) return text;
  return Array.from(text.slice(0, READ_CHARS * 2))
    .slice(0, READ_CHARS)
    .join('');
}

/** `text` without whitespace at its ends, scanned character by character from the end. */
function trimSpace(text: string): string {
  let end = text.length;
  while (end > 0 && IS_SPACE.test(text.charAt(end - 1))) end -= 1;
  return text.slice(0, end).replace(LEADING_SPACE, '');
}

/**
 * A prompt preview without the blocks injected ahead of the user's words (several in a row, with
 * whitespace between them), trimmed. Stripping stops at the first thing that is not such a block,
 * so the user's own text, HTML tags included, is kept. A preview of nothing but blocks reads as ''.
 * The helper strips the same way before it cuts the preview (`strip_leading_blocks`); keep the two
 * in step.
 *
 * Previews stored before the helper did were cut at {@link PROMPT_PREVIEW_CHARS}, often inside a
 * long injected block. A preview the helper cut that still starts with an injected block's opening
 * tag, never closed, is taken for such a cut-off block and reads as '' too, so Home falls back to
 * the next title source. A preview that was not cut keeps an unclosed tag as it is.
 */
export function stripInjectedBlocks(preview: string): string {
  let rest = head(preview);
  for (let match = LEADING_BLOCK.exec(rest); match; match = LEADING_BLOCK.exec(rest)) {
    rest = rest.slice(match[0].length);
  }
  // Stripping stopped at an opening tag, so it has no closing tag: cut off, if the helper cut it.
  if (LEADING_OPEN_TAG.test(rest) && wasCut(preview)) return '';
  return trimSpace(rest);
}
