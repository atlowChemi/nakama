import { describe, expect, it } from 'vitest';

import { atBottom, FOLLOW_SLACK_PX, indexAt, layout, totalHeight, visibleRange } from './virtual';

/** Ten items: measured ones are 100 px, the rest the 50 px estimate. */
function tenItems(measured: ReadonlySet<number> = new Set()) {
  return layout(10, (index) => (measured.has(index) ? 100 : undefined), 50);
}

describe('layout', () => {
  it('adds measured heights and estimates', () => {
    const list = tenItems(new Set([0, 1]));
    expect(list.starts[0]).toBe(0);
    expect(list.starts[2]).toBe(200);
    expect(list.starts[3]).toBe(250);
    expect(totalHeight(list)).toBe(200 + 8 * 50);
  });

  it('is empty without items', () => {
    const list = layout(0, () => undefined, 50);
    expect(totalHeight(list)).toBe(0);
    expect(indexAt(list, 100)).toBe(0);
    expect(visibleRange(list, 0, 500, 100)).toEqual({ start: 0, end: 0 });
  });
});

describe('indexAt', () => {
  it('finds the item at an offset', () => {
    const list = tenItems();
    expect(indexAt(list, 0)).toBe(0);
    expect(indexAt(list, 49)).toBe(0);
    expect(indexAt(list, 50)).toBe(1);
    expect(indexAt(list, 499)).toBe(9);
    expect(indexAt(list, 10_000)).toBe(9);
  });
});

describe('visibleRange', () => {
  it('covers the window and the overscan on each side', () => {
    const list = tenItems();
    // 150 to 350 px with the overscan: items 3 to 6, and 7, which starts right at the edge.
    expect(visibleRange(list, 200, 100, 50)).toEqual({ start: 3, end: 8 });
  });

  it('keeps a pinned item rendered', () => {
    const list = tenItems();
    expect(visibleRange(list, 400, 100, 0, 1)).toEqual({ start: 1, end: 10 });
    expect(visibleRange(list, 0, 100, 0, 8)).toEqual({ start: 0, end: 9 });
  });

  it('scales to a long conversation', () => {
    const list = layout(100_000, () => undefined, 80);
    const range = visibleRange(list, 4_000_000, 800, 600);
    expect(range.end - range.start).toBeLessThan(40);
    expect(list.starts[range.start]).toBeLessThanOrEqual(4_000_000 - 600);
  });
});

describe('atBottom', () => {
  it('counts the last few pixels as the bottom', () => {
    expect(atBottom(900, 100, 1000)).toBe(true);
    expect(atBottom(900 - FOLLOW_SLACK_PX, 100, 1000)).toBe(true);
    expect(atBottom(900 - FOLLOW_SLACK_PX - 1, 100, 1000)).toBe(false);
    expect(atBottom(0, 500, 300)).toBe(true);
  });
});
