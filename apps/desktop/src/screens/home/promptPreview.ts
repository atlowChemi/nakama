/**
 * A leading block an app or another session injects ahead of the user's words, such as
 * `<system-reminder>…</system-reminder>`: a tag made of `[a-z0-9_-]`, up to its first closing tag.
 */
const LEADING_BLOCK = /^\s*<([a-z0-9_-]+)>[\s\S]*?<\/\1>/;

/** An opening tag of the same form at the start, whatever follows it. */
const LEADING_OPEN_TAG = /^\s*<[a-z0-9_-]+>/;

/**
 * A prompt preview without the blocks injected ahead of the user's words (several in a row, with
 * whitespace between them), trimmed. Stripping stops at the first thing that is not such a block,
 * so a tag in the user's own text is kept. A preview of nothing but blocks reads as ''.
 *
 * The helper strips these blocks before it cuts the preview; this cleans previews stored before
 * it did. Those were cut at 500 characters, often inside a long injected block, so a preview that
 * still starts with an opening tag that is never closed is taken for a cut-off block and reads as
 * '' too, and Home falls back to the next title source. (The helper itself keeps an unclosed tag:
 * it sees the whole prompt, so an unclosed tag there is not a cut-off block.)
 */
export function stripInjectedBlocks(preview: string): string {
  let rest = preview;
  for (let match = LEADING_BLOCK.exec(rest); match; match = LEADING_BLOCK.exec(rest)) {
    rest = rest.slice(match[0].length);
  }
  // Stripping stopped at an opening tag, so it has no matching closing tag: a cut-off block.
  if (LEADING_OPEN_TAG.test(rest)) return '';
  return rest.trim();
}
