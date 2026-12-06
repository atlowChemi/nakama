/**
 * JSON in a tool call: its input, and a result that is an object or an array, pretty-printed and
 * highlighted as JSON. Only complete JSON is shown so: a result cut short stays plain, as does
 * anything larger than {@link MAX_JSON_CHARS}, so highlighting never stalls the page.
 */
import { highlightable } from './highlight';

/**
 * The most characters of JSON highlighted, before and after pretty-printing. Text over it stays as
 * it is, and is never parsed. Well under the highlighter's own cap: a tool's result can be large,
 * and a row is highlighted on the page's main thread when it is expanded.
 */
export const MAX_JSON_CHARS = 20_000;

/** The highlighter's name for JSON. */
export const JSON_LANG = 'json';

/** Whether `text` is small enough to highlight as JSON. */
export function jsonHighlightable(text: string): boolean {
  return text.length <= MAX_JSON_CHARS && highlightable(text);
}

/** `value` pretty-printed, two spaces a level. */
export function prettyJson(value: unknown): string {
  return JSON.stringify(value, null, 2);
}

/**
 * `text` pretty-printed when, trimmed, it is a JSON object or array no larger than
 * {@link MAX_JSON_CHARS} pretty-printed; null otherwise (words, a number, a log, broken JSON), so
 * the text stays as it is.
 */
export function jsonText(text: string): string | null {
  const trimmed = text.trim();
  if (trimmed.length > MAX_JSON_CHARS) return null;
  const first = trimmed.charAt(0);
  const last = trimmed.charAt(trimmed.length - 1);
  if (!((first === '{' && last === '}') || (first === '[' && last === ']'))) return null;
  let value: unknown;
  try {
    value = JSON.parse(trimmed);
  } catch {
    return null;
  }
  if (typeof value !== 'object' || value === null) return null;
  const pretty = prettyJson(value);
  return jsonHighlightable(pretty) ? pretty : null;
}
