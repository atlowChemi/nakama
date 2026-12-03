import { describe, expect, it } from 'vitest';

import { durationText, pickedOptions } from './conversation';

describe('durationText', () => {
  it('says short durations in milliseconds, then seconds, then minutes', () => {
    expect(durationText(0)).toBe('0 ms');
    expect(durationText(420.4)).toBe('420 ms');
    expect(durationText(1234)).toBe('1.2 s');
    expect(durationText(9999)).toBe('9.9 s');
    expect(durationText(42_400)).toBe('42 s');
    expect(durationText(180_000)).toBe('3 min');
    expect(durationText(184_000)).toBe('3 min 4 s');
  });
});

describe('pickedOptions', () => {
  const options = ['Lint', 'Types', 'Unit tests'];

  it('picks the option the answer names', () => {
    expect(pickedOptions(options, 'Types', false)).toEqual({ picked: ['Types'], other: null });
  });

  it('reads a multi-select answer as its labels joined by commas', () => {
    expect(pickedOptions(options, 'Lint, Unit tests', true)).toEqual({
      picked: ['Lint', 'Unit tests'],
      other: null,
    });
  });

  it('keeps an answer that is none of the options as the user wrote it', () => {
    expect(pickedOptions(options, 'Lint, and more', true)).toEqual({
      picked: [],
      other: 'Lint, and more',
    });
    expect(pickedOptions(options, 'Lint, Types', false)).toEqual({
      picked: [],
      other: 'Lint, Types',
    });
  });

  it('picks nothing for no answer', () => {
    expect(pickedOptions(options, null, false)).toEqual({ picked: [], other: null });
  });
});
