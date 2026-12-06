import { describe, expect, it } from 'vitest';

import { jsonHighlightable, jsonText, MAX_JSON_CHARS, prettyJson } from './json';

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
