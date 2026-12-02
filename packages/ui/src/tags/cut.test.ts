import { describe, expect, it } from 'vitest';

import { cutText, MAX_TAG_CHARS } from './cut';

describe('cutText', () => {
  it('keeps text of up to 16 characters whole', () => {
    expect(cutText('Cursor')).toBe('Cursor');
    expect(cutText('x'.repeat(MAX_TAG_CHARS))).toBe('x'.repeat(MAX_TAG_CHARS));
  });

  it('cuts longer text at 16 characters, with an ellipsis and no trailing space', () => {
    expect(cutText('x'.repeat(MAX_TAG_CHARS + 1))).toBe(`${'x'.repeat(MAX_TAG_CHARS)}…`);
    expect(cutText('Some Agent With A Long Name CLI')).toBe('Some Agent With…');
  });

  it('counts what the reader sees as one character as one', () => {
    const family = '👩‍👩‍👧';
    expect(cutText(family.repeat(MAX_TAG_CHARS))).toBe(family.repeat(MAX_TAG_CHARS));
    expect(cutText(`${family.repeat(MAX_TAG_CHARS)}a`)).toBe(`${family.repeat(MAX_TAG_CHARS)}…`);
  });
});
