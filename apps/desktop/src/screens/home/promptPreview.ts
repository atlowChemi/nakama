/**
 * A leading block an app or another session injects ahead of the user's words, such as
 * `<system-reminder>…</system-reminder>`: a tag made of `[a-z0-9_-]`, up to its first closing tag.
 */
const LEADING_BLOCK = /^\s*<([a-z0-9_-]+)>[\s\S]*?<\/\1>/;

/**
 * A prompt preview without the blocks injected ahead of the user's words (several in a row, with
 * whitespace between them), trimmed. Stops at the first thing that is not such a block (an
 * unclosed tag, other text), so a tag in the user's own text is kept. The helper strips these
 * itself; this cleans previews stored before it did. A preview of nothing but blocks reads as ''.
 */
export function stripInjectedBlocks(preview: string): string {
  let rest = preview;
  for (let match = LEADING_BLOCK.exec(rest); match; match = LEADING_BLOCK.exec(rest)) {
    rest = rest.slice(match[0].length);
  }
  return rest.trim();
}
