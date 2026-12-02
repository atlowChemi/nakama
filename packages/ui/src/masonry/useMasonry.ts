import { onScopeDispose, type Ref, ref, watch } from 'vue';

/**
 * A masonry layout for a CSS grid, without `grid-template-rows: masonry` (which Safari 26.0-level
 * WebKit, the minimum supported webview, does not have): the grid's rows are
 * {@link MASONRY_ROW_PX} tall with no row gap, and each item spans as many rows as its height plus
 * {@link MASONRY_GAP_PX} needs. An item is then only as tall as its content, and the next item in
 * its column starts right below it. Items stay in DOM order (the grid's default, sparse
 * placement), so Tab and screen-reader order are unchanged.
 */

/**
 * The height of one grid row in masonry mode: 1 px, so the space below an item is exactly the gap,
 * as across.
 */
export const MASONRY_ROW_PX = 1;

/** The space between items, across and down. */
export const MASONRY_GAP_PX = 12;

/** How many {@link MASONRY_ROW_PX} rows an item `height` pixels tall spans, its gap included. */
export function masonrySpan(
  height: number,
  rowPx = MASONRY_ROW_PX,
  gapPx = MASONRY_GAP_PX,
): number {
  if (!Number.isFinite(height) || height < 0) return 1;
  return Math.max(1, Math.ceil((height + gapPx) / rowPx));
}

/** The CSS custom properties the grid's stylesheet reads, so it and the spans share one source. */
export const MASONRY_STYLE: Readonly<Record<string, string>> = {
  '--masonry-row': `${MASONRY_ROW_PX}px`,
  '--masonry-gap': `${MASONRY_GAP_PX}px`,
};

export interface Masonry {
  /**
   * True once every item has its span. Until then the grid lays out as an ordinary one (rows as
   * tall as their tallest item), so items never overlap before they are measured.
   */
  readonly ready: Readonly<Ref<boolean>>;
}

/** The grid's items: its child elements. */
function items(element: HTMLElement): HTMLElement[] {
  return Array.from(element.children).filter((child) => child instanceof HTMLElement);
}

/** An item's border-box height from a resize entry, or null when the entry does not carry it. */
function entryHeight(entry: ResizeObserverEntry): number | null {
  const size = entry.borderBoxSize?.[0];
  return size ? size.blockSize : null;
}

/**
 * Lays out `grid`'s children as masonry. A `ResizeObserver` reports each child's height whenever
 * it changes (rows added or removed, text wrapping, a window resize, a column-count change), and
 * a `MutationObserver` notices children added or removed. Spans are written all at once, all reads
 * before all writes, so the layout is never forced twice: at once when the ResizeObserver reports
 * (it runs after layout and before paint, so a card that grew is never painted over the next
 * one), else in the next animation frame (new items, and the first layout, before first paint).
 * Writing a span inside the ResizeObserver callback cannot loop: items are `align-self: start`, so
 * a span never changes an item's height. Call in a component's
 * setup: the observers stop when it unmounts. Nothing animates.
 */
export function useMasonry(grid: Readonly<Ref<HTMLElement | null>>): Masonry {
  const ready = ref(false);
  // Heights the ResizeObserver reported, by item; items it has not reported on are measured.
  const heights = new WeakMap<Element, number>();
  let frame: number | null = null;
  let resizes: ResizeObserver | null = null;
  let mutations: MutationObserver | null = null;

  function layout(): void {
    frame = null;
    const element = grid.value;
    if (!element) return;
    const children = items(element);
    // Every read first…
    const spans = children.map((child) =>
      masonrySpan(heights.get(child) ?? child.getBoundingClientRect().height),
    );
    // …then every write.
    children.forEach((child, index) => {
      const span = `span ${spans[index]}`;
      if (child.style.getPropertyValue('grid-row-end') !== span) {
        child.style.setProperty('grid-row-end', span);
      }
    });
    ready.value = true;
  }

  function schedule(): void {
    frame ??= requestAnimationFrame(layout);
  }

  /** Observes every current child; observing one twice is a no-op. */
  function observeChildren(element: HTMLElement): void {
    if (resizes) for (const child of items(element)) resizes.observe(child);
  }

  function stop(): void {
    resizes?.disconnect();
    mutations?.disconnect();
    resizes = null;
    mutations = null;
    if (frame !== null) cancelAnimationFrame(frame);
    frame = null;
  }

  function start(element: HTMLElement): void {
    // Without ResizeObserver the grid stays an ordinary one.
    if (typeof ResizeObserver === 'undefined') return;
    resizes = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const height = entryHeight(entry);
        if (height === null) heights.delete(entry.target);
        else heights.set(entry.target, height);
      }
      // Now, not in a frame: this runs before paint, and a frame would paint the old spans first.
      if (frame !== null) cancelAnimationFrame(frame);
      layout();
    });
    mutations = new MutationObserver((records) => {
      for (const record of records) {
        for (const node of record.removedNodes) {
          if (node instanceof Element) resizes?.unobserve(node);
        }
      }
      observeChildren(element);
      schedule();
    });
    mutations.observe(element, { childList: true });
    observeChildren(element);
    // Requested before the first paint, so items are laid out before they are first shown.
    schedule();
  }

  watch(
    grid,
    (element) => {
      stop();
      ready.value = false;
      if (element) start(element);
    },
    { flush: 'post', immediate: true },
  );
  onScopeDispose(stop);

  return { ready };
}
