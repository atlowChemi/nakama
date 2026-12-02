/**
 * `text` cut to at most `max` characters (whole user-perceived characters, so an emoji or an
 * accented letter is never split), ending in "…" when it was cut.
 */
export function cutText(text: string, max: number): string {
  const characters = [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text)];
  if (characters.length <= max) return text;
  const kept = characters
    .slice(0, Math.max(0, max - 1))
    .map(({ segment }) => segment)
    .join('')
    .trimEnd();
  return `${kept}…`;
}
