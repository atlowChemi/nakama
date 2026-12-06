<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { useVirtualList } from './useVirtualList';

const props = withDefaults(
  defineProps<{
    /** Each item's key, in order: a stable id. The default slot renders the item at an index. */
    keys: readonly string[];
    /** What the list holds, for assistive technology, such as "Conversation". */
    label: string;
    /** The height to assume for an item not rendered yet, in pixels. */
    estimate?: number;
    /** More items are on their way (the first read is not complete): `aria-busy`. */
    busy?: boolean;
  }>(),
  { estimate: 80, busy: false },
);

defineSlots<{
  /** The item at `index`, whose key is `itemKey`. */
  default(props: { index: number; itemKey: string }): unknown;
}>();

const scroller = useTemplateRef<HTMLElement>('scroller');
const list = useVirtualList({ scroller, keys: () => props.keys, estimate: props.estimate });
const { range, before, after, following, track, scrollToBottom, reset } = list;

/** The indexes to render, in order. */
function rendered(): number[] {
  const { start, end } = range.value;
  return Array.from({ length: end - start }, (_, offset) => start + offset);
}

defineExpose({ scrollToBottom, reset, following });
</script>

<template>
  <!-- A long list of items of different heights, of which only those near the visible part are
       rendered (PRD 08 FR-7). It follows its bottom as items arrive, until the user scrolls up;
       then "Jump to latest", under the list, brings it back (FR-6). The element scrolls itself: give it a height
       (flex: 1 in a column, or a max-height). Other attributes (data-test) go to the scroller. -->
  <div class="virtual-feed">
    <div ref="scroller" class="virtual-feed-scroller" tabindex="0">
      <ol class="virtual-feed-list" :aria-label="label" :aria-busy="busy || undefined">
        <li class="virtual-feed-space" aria-hidden="true" :style="{ height: `${before}px` }" />
        <li
          v-for="index in rendered()"
          :key="keys[index]"
          :ref="(element) => track(keys[index] ?? '', element as Element | null)"
          class="virtual-feed-item"
          :data-virtual-key="keys[index]"
          :aria-setsize="keys.length"
          :aria-posinset="index + 1"
        >
          <slot :index :item-key="keys[index] ?? ''" />
        </li>
        <li class="virtual-feed-space" aria-hidden="true" :style="{ height: `${after}px` }" />
      </ol>
    </div>
    <button
      v-if="!following && keys.length > 0"
      type="button"
      class="virtual-feed-latest"
      data-test="jump-to-latest"
      @click="scrollToBottom"
    >
      Jump to latest
    </button>
  </div>
</template>

<style scoped>
.virtual-feed {
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.virtual-feed-scroller {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  /* The list keeps what is in view itself (useVirtualList); the browser's anchoring would fight it. */
  overflow-anchor: none;
}

.virtual-feed-scroller:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: -2px;
}

/* A parent may centre the items in a column of its own (`--feed-column`, gutters included) while
   the feed scrolls from edge to edge. */
.virtual-feed-list {
  box-sizing: border-box;
  max-width: var(--feed-column, none);
  margin: 0 auto;
  padding: 0 var(--feed-gutter, 0);
  list-style: none;
}

.virtual-feed-space {
  /* Holds the place of the items not rendered. */
  display: block;
}

.virtual-feed-item {
  /* Margins inside items would not be measured: items space themselves with padding. */
  display: flow-root;
}

.virtual-feed-latest {
  /* Under the list, not over it: it never covers an item's controls (Q31). */
  position: relative;
  flex: none;
  align-self: center;
  margin-block-start: 8px;
  min-height: 32px;
  padding: 6px 14px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-full);
  background: var(--color-surface);
  box-shadow: var(--shadow-overlay);
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-sm);
  cursor: pointer;
}

.virtual-feed-latest::before {
  /* A 44 px hit area around the 32 px pill (Q31). */
  position: absolute;
  inset: -6px;
  content: '';
}

.virtual-feed-latest:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}
</style>
