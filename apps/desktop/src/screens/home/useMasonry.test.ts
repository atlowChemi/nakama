import { describe, expect, it } from 'vitest';

import { MASONRY_GAP_PX, MASONRY_ROW_PX, masonrySpan } from './useMasonry';

describe('masonrySpan', () => {
  it('spans the rows a height and the gap below it need, rounded up', () => {
    // 1 px rows, so the space below a card is exactly the gap, as across.
    expect(MASONRY_ROW_PX).toBe(1);
    expect(MASONRY_GAP_PX).toBe(12);
    expect(masonrySpan(100)).toBe(112);
    expect(masonrySpan(100.5)).toBe(113);
    expect(masonrySpan(0)).toBe(12);
    expect(masonrySpan(50, 4, 12)).toBe(16);
    expect(masonrySpan(51, 4, 12)).toBe(16);
    expect(masonrySpan(53, 4, 12)).toBe(17);
  });

  it('spans one row for a height it cannot use', () => {
    expect(masonrySpan(Number.NaN)).toBe(1);
    expect(masonrySpan(-5)).toBe(1);
  });
});
