import { describe, expect, it } from 'vitest';

import { cutText } from './cut';

describe('cutText', () => {
  it('keeps a label that fits', () => {
    expect(cutText('Cursor', 16)).toBe('Cursor');
    expect(cutText('A'.repeat(16), 16)).toBe('A'.repeat(16));
  });

  it('cuts a longer one to the limit, ellipsis included', () => {
    const cut = cutText('An agent with a long name', 16);
    expect(cut).toBe('An agent with a…');
    expect(cut).toHaveLength(16);
  });

  it('never splits a character made of several code points', () => {
    expect(cutText('👩‍💻👩‍💻👩‍💻👩‍💻', 3)).toBe('👩‍💻👩‍💻…');
    expect(cutText('éééé', 3)).toBe('éé…');
  });

  it('drops spaces before the ellipsis', () => {
    expect(cutText('Background job runner', 12)).toBe('Background…');
  });
});
