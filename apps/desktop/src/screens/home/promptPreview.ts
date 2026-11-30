/**
 * Whitespace around injected blocks: JavaScript's `\s` (which has U+FEFF) and U+0085, so Home
 * agrees with the helper (Unicode white space and U+FEFF; `is_space` in `hook/lenient.rs`).
 */
const SPACE = String.raw`[\s\u0085]`;

/**
 * The name of an injected block's tag: `[a-z0-9_-]` with a `-` or `_`, as every harness tag
 * (`system-reminder`, `command-name`, `ide_selection`) and no HTML element (`<b>`, `<br>`).
 */
const TAG = String.raw`[a-z0-9_-]*[_-][a-z0-9_-]*`;

/** A leading injected block, such as `<system-reminder>…</system-reminder>`, to its first closing tag. */
const LEADING_BLOCK = new RegExp(String.raw`^${SPACE}*<(${TAG})>[\s\S]*?<\/\1>`);

/** An injected block's opening tag at the start, whatever follows it. */
const LEADING_OPEN_TAG = new RegExp(String.raw`^${SPACE}*<${TAG}>`);

const EDGE_SPACE = new RegExp(String.raw`^${SPACE}+|${SPACE}+$`, 'g');

/**
 * How long the helper cuts a prompt preview, ending in {@link ELLIPSIS}
 * (`nakama_schema::limits::PROMPT_PREVIEW_CHARS`, in characters).
 */
const PROMPT_PREVIEW_CHARS = 500;
const ELLIPSIS = '…';

/** Whether the helper cut `preview` to its limit: that many characters, ending in an ellipsis. */
function wasCut(preview: string): boolean {
  return preview.endsWith(ELLIPSIS) && Array.from(preview).length === PROMPT_PREVIEW_CHARS;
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
  let rest = preview;
  for (let match = LEADING_BLOCK.exec(rest); match; match = LEADING_BLOCK.exec(rest)) {
    rest = rest.slice(match[0].length);
  }
  // Stripping stopped at an opening tag, so it has no closing tag: cut off, if the helper cut it.
  if (LEADING_OPEN_TAG.test(rest) && wasCut(preview)) return '';
  return rest.replace(EDGE_SPACE, '');
}
