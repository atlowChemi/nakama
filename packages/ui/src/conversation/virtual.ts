/**
 * The layout of a virtualized list whose items have different heights (PRD 08 FR-7): where each
 * item starts, from the heights measured so far and an estimate for the rest, and which items
 * fall inside a window of the scroll area. Pure: no DOM, so it is tested without one.
 */

/** Where items start, and the list's full height. */
export interface Layout {
  /** `starts[i]` is item `i`'s top, in pixels from the list's top; one more entry, the total. */
  readonly starts: Float64Array;
}

/** Lays out `count` items: each one's measured height, or `estimate` when not measured yet. */
export function layout(
  count: number,
  heightOf: (index: number) => number | undefined,
  estimate: number,
): Layout {
  const starts = new Float64Array(count + 1);
  for (let index = 0; index < count; index += 1) {
    starts[index + 1] = (starts[index] ?? 0) + (heightOf(index) ?? estimate);
  }
  return { starts };
}

/** The list's full height. */
export function totalHeight({ starts }: Layout): number {
  return starts.at(-1) ?? 0;
}

/** The index of the item at `offset` pixels from the top: the last one starting at or above it. */
export function indexAt({ starts }: Layout, offset: number): number {
  const count = starts.length - 1;
  if (count <= 0) return 0;
  let low = 0;
  let high = count - 1;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if ((starts[middle] ?? 0) <= offset) low = middle;
    else high = middle - 1;
  }
  return low;
}

/** The items to render: `start` up to, not including, `end`. */
export interface Range {
  readonly start: number;
  readonly end: number;
}

/**
 * The items that show between `top` and `top + height`, with `overscan` pixels more on each side
 * so a quick scroll does not reveal empty space, plus `pinned` (an item that holds focus).
 */
export function visibleRange(
  list: Layout,
  top: number,
  height: number,
  overscan: number,
  pinned?: number,
): Range {
  const count = list.starts.length - 1;
  if (count <= 0) return { start: 0, end: 0 };
  let start = indexAt(list, Math.max(0, top - overscan));
  let end = Math.min(count, indexAt(list, top + height + overscan) + 1);
  if (pinned !== undefined && pinned >= 0 && pinned < count) {
    start = Math.min(start, pinned);
    end = Math.max(end, pinned + 1);
  }
  return { start, end };
}

/** How close to the bottom, in pixels, still counts as at the bottom: the list follows new items. */
export const FOLLOW_SLACK_PX = 24;

/** Whether a scroll area scrolled to `top` shows its bottom, within {@link FOLLOW_SLACK_PX}. */
export function atBottom(top: number, viewport: number, content: number): boolean {
  return content - (top + viewport) <= FOLLOW_SLACK_PX;
}
