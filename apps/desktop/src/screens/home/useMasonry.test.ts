import { describe, expect, it } from 'vitest';

import { MASONRY_GAP_PX, MASONRY_ROW_PX, masonrySpan } from './useMasonry';

describe('masonrySpan', () => {
  it('spans the rows a height and the gap below it need, rounded up', () => {
    expect(MASONRY_ROW_PX).toBe(4);
    expect(MASONRY_GAP_PX).toBe(12);
    expect(masonrySpan(100)).toBe(28);
    expect(masonrySpan(101)).toBe(29);
    expect(masonrySpan(100.5)).toBe(29);
    expect(masonrySpan(0)).toBe(3);
    expect(masonrySpan(50, 10, 0)).toBe(5);
  });

  it('spans one row for a height it cannot use', () => {
    expect(masonrySpan(Number.NaN)).toBe(1);
    expect(masonrySpan(-5)).toBe(1);
  });
});
