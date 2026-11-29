import { describe, expect, it } from 'vitest';

import { elapsedParts, formatLong, formatShort } from './format';

const S = 1000;
const M = 60 * S;
const H = 60 * M;
const D = 24 * H;

describe('elapsed time formats', () => {
  it.each([
    [0, 'just now', 'just now'],
    [999, 'just now', 'just now'],
    [1 * S, '1s', '1 second'],
    [40 * S, '40s', '40 seconds'],
    [59 * S + 999, '59s', '59 seconds'],
    [1 * M, '1m', '1 minute'],
    [12 * M + 59 * S, '12m', '12 minutes'],
    [59 * M + 59 * S, '59m', '59 minutes'],
    [1 * H, '1h', '1 hour'],
    [3 * H + 59 * M, '3h', '3 hours'],
    [23 * H + 59 * M, '23h', '23 hours'],
    [1 * D, '1d', '1 day'],
    [9 * D + 5 * H, '9d', '9 days'],
  ])('%i ms is %s', (ms, short, long) => {
    const parts = elapsedParts(ms);
    expect(formatShort(parts)).toBe(short);
    expect(formatLong(parts)).toBe(long);
  });

  it('adds "ago" on request', () => {
    const parts = elapsedParts(2 * M);
    expect(formatShort(parts, true)).toBe('2m ago');
    expect(formatLong(parts, true)).toBe('2 minutes ago');
  });

  it('says "just now" without "ago" under a second', () => {
    const parts = elapsedParts(500);
    expect(formatShort(parts, true)).toBe('just now');
    expect(formatLong(parts, true)).toBe('just now');
  });

  it('counts a time in the future, or no time at all, as just now', () => {
    for (const ms of [-5 * S, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(formatShort(elapsedParts(ms), true)).toBe('just now');
      expect(formatLong(elapsedParts(ms), true)).toBe('just now');
    }
  });
});
