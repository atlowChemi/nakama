import {
  computed,
  type ComputedRef,
  nextTick,
  onScopeDispose,
  type Ref,
  ref,
  shallowRef,
  triggerRef,
  watch,
} from 'vue';

import { atBottom, layout, type Range, totalHeight, visibleRange } from './virtual';

/** How many items away a focused item may be and still be kept rendered. */
const MAX_PIN_DISTANCE = 50;

export interface VirtualListOptions {
  /** The element that scrolls. */
  readonly scroller: Readonly<Ref<HTMLElement | null>>;
  /** Each item's key, in order: a stable id, so a measured height follows its item. */
  readonly keys: () => readonly string[];
  /** The height to assume for an item not measured yet, in pixels. */
  readonly estimate: number;
  /** Pixels rendered beyond each edge of the scroller. */
  readonly overscan?: number;
}

export interface VirtualList {
  /** The items to render. */
  readonly range: ComputedRef<Range>;
  /** The space above the first rendered item, in pixels. */
  readonly before: ComputedRef<number>;
  /** The space below the last rendered item, in pixels. */
  readonly after: ComputedRef<number>;
  /**
   * Whether the list follows its bottom: new items and items that grow keep the last one in view.
   * True at first and after {@link VirtualList.scrollToBottom}; false once the user scrolls up.
   */
  readonly following: Readonly<Ref<boolean>>;
  /** Measures the rendered element of item `key` (a function ref); `null` stops measuring it. */
  readonly track: (key: string, element: Element | null) => void;
  /** Scrolls to the last item and follows the bottom again. */
  readonly scrollToBottom: () => void;
  /** Forgets every measured height and follows the bottom: a different list starts. */
  readonly reset: () => void;
}

/**
 * Virtualizes a list of items of different heights inside `scroller` (PRD 08 FR-6 and FR-7): only
 * the items near the visible part are rendered, each measured as it renders, with estimates for the
 * rest. The list follows its bottom while it is scrolled to the bottom, and stops as soon as the
 * user scrolls up; an item that changes height above the visible part does not move what is
 * visible. An item that holds focus stays rendered while it is near. Call it in a component's
 * setup.
 */
export function useVirtualList(options: VirtualListOptions): VirtualList {
  const overscan = options.overscan ?? 600;
  /** Measured heights by key. Triggered when one changes, so the layout is computed again. */
  const heights = shallowRef(new Map<string, number>());
  const top = ref(0);
  const viewport = ref(0);
  const following = ref(true);
  const focused = shallowRef<string | null>(null);

  const keys = computed(() => options.keys());
  const indexOf = computed(() => new Map(keys.value.map((key, index) => [key, index])));
  const list = computed(() => {
    const known = heights.value;
    const all = keys.value;
    return layout(
      all.length,
      (index) => {
        const key = all[index];
        return key === undefined ? undefined : known.get(key);
      },
      options.estimate,
    );
  });

  const range = computed(() => {
    const pinnedKey = focused.value;
    const pinned = pinnedKey === null ? undefined : indexOf.value.get(pinnedKey);
    const plain = visibleRange(list.value, top.value, viewport.value, overscan);
    const near =
      pinned !== undefined &&
      pinned >= plain.start - MAX_PIN_DISTANCE &&
      pinned < plain.end + MAX_PIN_DISTANCE;
    return near ? visibleRange(list.value, top.value, viewport.value, overscan, pinned) : plain;
  });
  const before = computed(() => list.value.starts[range.value.start] ?? 0);
  const after = computed(
    () => totalHeight(list.value) - (list.value.starts[range.value.end] ?? totalHeight(list.value)),
  );

  /** Pixels to add to the scroll position once the DOM shows the new heights. */
  let anchorShift = 0;
  /** Where the list itself last scrolled to, until its scroll event: that one is not the user's. */
  let ownScroll: number | null = null;

  function scrollTo(target: number): void {
    const scroller = options.scroller.value;
    if (!scroller) return;
    scroller.scrollTop = target;
    top.value = scroller.scrollTop;
    ownScroll = scroller.scrollTop;
  }

  function bottom(): void {
    const scroller = options.scroller.value;
    if (!scroller) return;
    scrollTo(scroller.scrollHeight - scroller.clientHeight);
  }

  /** After the DOM has the new layout: keep the bottom in view, or what was in view. */
  function settle(): void {
    void nextTick(() => {
      if (following.value) bottom();
      else if (anchorShift !== 0) scrollTo(top.value + anchorShift);
      anchorShift = 0;
    });
  }

  const elements = new WeakMap<Element, string>();
  const byKey = new Map<string, Element>();
  const observer =
    typeof ResizeObserver === 'undefined'
      ? null
      : new ResizeObserver((entries) => {
          let changed = false;
          for (const entry of entries) {
            const key = elements.get(entry.target);
            if (key === undefined) continue;
            const height = entry.borderBoxSize[0]?.blockSize ?? entry.contentRect.height;
            const old = heights.value.get(key) ?? options.estimate;
            if (height === heights.value.get(key)) continue;
            heights.value.set(key, height);
            changed = true;
            // An item above the visible part moved everything below it.
            const index = indexOf.value.get(key);
            const start = index === undefined ? undefined : list.value.starts[index];
            if (start !== undefined && start < top.value) anchorShift += height - old;
          }
          if (!changed) return;
          triggerRef(heights);
          settle();
        });

  function track(key: string, element: Element | null): void {
    if (!observer) return;
    const old = byKey.get(key);
    if (old === element) return;
    if (old) {
      observer.unobserve(old);
      elements.delete(old);
      byKey.delete(key);
    }
    if (!element) return;
    elements.set(element, key);
    byKey.set(key, element);
    observer.observe(element);
  }

  /**
   * Any scroll up by the user stops following, however small: the next item must not snap the
   * reader back (FR-6). Back at the bottom, the list follows again. The list's own scrolls (to the
   * bottom, or a shift that keeps what is in view) and the browser pulling the position in when
   * the content shrinks under a list at its very bottom change nothing.
   */
  function onScroll(): void {
    const scroller = options.scroller.value;
    if (!scroller) return;
    const previous = top.value;
    const now = scroller.scrollTop;
    top.value = now;
    const ours = ownScroll !== null && Math.abs(now - ownScroll) < 1;
    ownScroll = null;
    if (ours) return;
    const end = scroller.scrollHeight - scroller.clientHeight;
    if (now < previous && now < end - 1) {
      following.value = false;
    } else if (atBottom(now, scroller.clientHeight, scroller.scrollHeight)) {
      following.value = true;
    }
  }

  function onFocusIn(event: FocusEvent): void {
    const target = event.target instanceof Element ? event.target : null;
    const item = target?.closest('[data-virtual-key]');
    focused.value = item?.getAttribute('data-virtual-key') ?? null;
  }

  function onFocusOut(event: FocusEvent): void {
    const scroller = options.scroller.value;
    const next = event.relatedTarget instanceof Node ? event.relatedTarget : null;
    if (!scroller || !next || !scroller.contains(next)) focused.value = null;
  }

  const sizeObserver =
    typeof ResizeObserver === 'undefined'
      ? null
      : new ResizeObserver(() => {
          const scroller = options.scroller.value;
          if (!scroller) return;
          viewport.value = scroller.clientHeight;
          if (following.value) bottom();
        });

  const stopScroller = watch(
    options.scroller,
    (scroller, old) => {
      if (old) {
        old.removeEventListener('scroll', onScroll);
        old.removeEventListener('focusin', onFocusIn);
        old.removeEventListener('focusout', onFocusOut);
        sizeObserver?.unobserve(old);
      }
      if (!scroller) return;
      scroller.addEventListener('scroll', onScroll, { passive: true });
      scroller.addEventListener('focusin', onFocusIn);
      scroller.addEventListener('focusout', onFocusOut);
      sizeObserver?.observe(scroller);
      viewport.value = scroller.clientHeight;
      top.value = scroller.scrollTop;
      settle();
    },
    { immediate: true, flush: 'post' },
  );

  // New items: keep the bottom in view while following.
  const stopKeys = watch(
    () => keys.value.length,
    () => {
      settle();
    },
    { flush: 'post' },
  );

  function scrollToBottom(): void {
    following.value = true;
    bottom();
    // Items measured on the way down change the height once more.
    settle();
  }

  function reset(): void {
    heights.value.clear();
    anchorShift = 0;
    following.value = true;
    triggerRef(heights);
    settle();
  }

  onScopeDispose(() => {
    stopScroller();
    stopKeys();
    observer?.disconnect();
    byKey.clear();
    sizeObserver?.disconnect();
    const scroller = options.scroller.value;
    scroller?.removeEventListener('scroll', onScroll);
    scroller?.removeEventListener('focusin', onFocusIn);
    scroller?.removeEventListener('focusout', onFocusOut);
  });

  return { range, before, after, following, track, scrollToBottom, reset };
}
