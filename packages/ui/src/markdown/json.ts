/**
 * JSON in a tool call: its input, and a result that is an object or an array, laid out and
 * highlighted as JSON. Only complete JSON is shown so: a result cut short stays plain, as does
 * anything larger than {@link MAX_JSON_CHARS}, so highlighting never stalls the page.
 */
import { highlightable } from './highlight';

/**
 * The most characters of JSON highlighted, before and after it is laid out. Text over it stays as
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

/** `{` or `[` to the bracket that closes it. */
const CLOSER: Readonly<Record<string, string>> = { '{': '}', '[': ']' };

/**
 * One-line JSON laid out two spaces a level, its text otherwise kept as written: strings, numbers,
 * keys and escapes are copied, never re-serialised, so `1.0`, a big integer, key order and
 * duplicate keys all stay as they are. Only whitespace outside strings changes. `text` must be
 * valid JSON.
 */
export function reindentJson(text: string): string {
  let out = '';
  let depth = 0;
  let inString = false;
  let escaped = false;
  const newline = (): string => `\n${'  '.repeat(depth)}`;
  for (let at = 0; at < text.length; at += 1) {
    const char = text.charAt(at);
    if (inString) {
      out += char;
      if (escaped) escaped = false;
      else if (char === '\\') escaped = true;
      else if (char === '"') inString = false;
      continue;
    }
    switch (char) {
      case '"':
        inString = true;
        out += char;
        break;
      case ' ':
      case '\t':
      case '\n':
      case '\r':
        break;
      case '{':
      case '[': {
        let next = at + 1;
        while (/\s/u.test(text.charAt(next))) next += 1;
        if (text.charAt(next) === CLOSER[char]) {
          // An empty object or array stays on its line.
          out += `${char}${CLOSER[char]}`;
          at = next;
        } else {
          depth += 1;
          out += char + newline();
        }
        break;
      }
      case '}':
      case ']':
        depth -= 1;
        out += newline() + char;
        break;
      case ',':
        out += `,${newline()}`;
        break;
      case ':':
        out += ': ';
        break;
      default:
        out += char;
    }
  }
  return out;
}

/**
 * `text` laid out to read when, trimmed, it is a JSON object or array no larger than
 * {@link MAX_JSON_CHARS} laid out; null otherwise (words, a number, a log, broken JSON), so the
 * text stays as it is. JSON already on several lines is kept as written; one-line JSON is
 * re-indented without changing a value ({@link reindentJson}).
 */
export function jsonText(text: string): string | null {
  const trimmed = text.trim();
  if (trimmed.length > MAX_JSON_CHARS) return null;
  const first = trimmed.charAt(0);
  const last = trimmed.charAt(trimmed.length - 1);
  if (!((first === '{' && last === '}') || (first === '[' && last === ']'))) return null;
  try {
    // Parsed only to know it is whole, valid JSON; what shows is the text as written.
    JSON.parse(trimmed);
  } catch {
    return null;
  }
  const laidOut = trimmed.includes('\n') ? trimmed : reindentJson(trimmed);
  return jsonHighlightable(laidOut) ? laidOut : null;
}
