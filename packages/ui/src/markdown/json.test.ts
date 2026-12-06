import { describe, expect, it } from 'vitest';

import { jsonHighlightable, jsonText, MAX_JSON_CHARS, prettyJson, reindentJson } from './json';

describe('jsonText', () => {
  it('pretty-prints an object or an array', () => {
    expect(jsonText('{"ok":true,"to":["lead"]}')).toBe(
      '{\n  "ok": true,\n  "to": [\n    "lead"\n  ]\n}',
    );
    expect(jsonText('[1,2]')).toBe('[\n  1,\n  2\n]');
  });

  it('trims the text around it', () => {
    expect(jsonText('\n  {"a": 1}\n')).toBe('{\n  "a": 1\n}');
  });

  it('keeps JSON already on several lines as written', () => {
    const written = '{\n    "z": 1,\n    "10": 1.0\n}';
    expect(jsonText(`\n${written}\n`)).toBe(written);
  });

  it('keeps an empty object or array', () => {
    expect(jsonText('{}')).toBe('{}');
    expect(jsonText(' [] ')).toBe('[]');
  });

  it('leaves text that is not an object or an array alone', () => {
    expect(jsonText('')).toBeNull();
    expect(jsonText('Message sent.')).toBeNull();
    expect(jsonText('42')).toBeNull();
    expect(jsonText('"a string"')).toBeNull();
    expect(jsonText('true')).toBeNull();
    expect(jsonText('null')).toBeNull();
  });

  it('leaves broken or partial JSON alone', () => {
    expect(jsonText('{"a": 1')).toBeNull();
    expect(jsonText('{"a": 1,}')).toBeNull();
    expect(jsonText('[1, 2] and more')).toBeNull();
    expect(jsonText('{"a": 1}\n{"b": 2}')).toBeNull();
    expect(jsonText('[INFO] started {pid}')).toBeNull();
  });

  it('leaves JSON larger than the cap alone, before or after pretty-printing', () => {
    const over = `[${'1,'.repeat(MAX_JSON_CHARS / 2)}1]`;
    expect(over.length).toBeGreaterThan(MAX_JSON_CHARS);
    expect(jsonText(over)).toBeNull();
    // Small as given, but over the cap once each number has a line of its own.
    const grows = `[${Array.from({ length: 4000 }, () => '1').join(',')}]`;
    expect(grows.length).toBeLessThan(MAX_JSON_CHARS);
    expect(jsonText(grows)).toBeNull();
  });
});

describe('jsonHighlightable', () => {
  it('takes JSON up to the cap', () => {
    expect(jsonHighlightable(prettyJson({ a: 1 }))).toBe(true);
    expect(jsonHighlightable('x'.repeat(MAX_JSON_CHARS))).toBe(true);
    expect(jsonHighlightable('x'.repeat(MAX_JSON_CHARS + 1))).toBe(false);
  });
});

/** The text with whitespace outside strings taken out, to compare with what went in. */
function squeezed(json: string): string {
  return reindentJson(json).replaceAll(/\n */gu, '').replaceAll('": ', '":');
}

describe('reindentJson keeps the text as written', () => {
  it('keeps big integers', () => {
    expect(jsonText('{"id":12345678901234567890}')).toBe('{\n  "id": 12345678901234567890\n}');
  });

  it('keeps numbers as written', () => {
    expect(jsonText('[1.0, 1E5, -0, 1e400, 0.10]')).toBe(
      '[\n  1.0,\n  1E5,\n  -0,\n  1e400,\n  0.10\n]',
    );
  });

  it('keeps key order, integer-like keys included, and duplicate keys', () => {
    expect(jsonText('{"z":1,"10":2,"2":3,"z":4}')).toBe(
      '{\n  "z": 1,\n  "10": 2,\n  "2": 3,\n  "z": 4\n}',
    );
  });

  it('keeps escapes, and brackets, commas and colons inside strings', () => {
    const text = String.raw`{"e":"caf\u00e9 \/ \"q\" \\","s":"{a: [1, 2]}"}`;
    expect(squeezed(text)).toBe(text);
    expect(jsonText(text)).toBe(
      `{\n  "e": ${String.raw`"caf\u00e9 \/ \"q\" \\"`},\n  "s": "{a: [1, 2]}"\n}`,
    );
  });

  it('keeps whitespace inside strings and drops it outside', () => {
    expect(reindentJson('{ "a" : "x  y\t" ,"b":[ ] , "c":{ } }')).toBe(
      '{\n  "a": "x  y\t",\n  "b": [],\n  "c": {}\n}',
    );
  });

  it('nests two spaces a level', () => {
    expect(reindentJson('{"a":[{"b":null},true]}')).toBe(
      '{\n  "a": [\n    {\n      "b": null\n    },\n    true\n  ]\n}',
    );
  });
});
