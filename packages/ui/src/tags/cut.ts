/** The most characters a tag shows: a longer text is cut there, with an ellipsis. */
export const MAX_TAG_CHARS = 16;

const graphemes = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

/**
 * `text` as a tag shows it: whole up to `max` characters (as the reader counts them: an emoji or
 * an accented letter is one), else its first `max` with an ellipsis, without trailing spaces.
 */
export function cutText(text: string, max: number = MAX_TAG_CHARS): string {
  const parts = Array.from(graphemes.segment(text), (part) => part.segment);
  if (parts.length <= max) return text;
  return `${parts.slice(0, max).join('').trimEnd()}…`;
}
