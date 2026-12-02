<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { useScrollMore } from './useScrollMore';

withDefaults(
  defineProps<{
    /** The heading. */
    title: string;
    /** A number beside the heading, in amber (what it counts needs you); none when null. */
    count?: number | null;
    /** What the number counts, for assistive technology, such as "3 sessions need you". */
    countLabel?: string | null;
  }>(),
  { count: null, countLabel: null },
);

const body = useTemplateRef<HTMLElement>('body');
const more = useScrollMore(body);
</script>

<template>
  <!-- A panel that fills its window, such as the menu bar popover: a header (the title, its count
       and an `aside` such as "oldest 12m"), a `notice` under it, the content (default slot), which
       scrolls when the panel is too short for it while the header and footer stay, and a `footer`.
       The content area is marked `data-panel-body`, so the window can measure its natural height.
       Content that may scroll needs something focusable in it (a list of links or buttons), so
       the keyboard can scroll it too (axe's scrollable-region-focusable). -->
  <section class="popover-panel" :aria-label="title" data-test="popover-panel">
    <header class="popover-panel-head">
      <div class="popover-panel-title">
        <h1 class="popover-panel-heading">{{ title }}</h1>
        <span v-if="count !== null" class="popover-panel-count" data-test="popover-panel-count"
          ><span :aria-hidden="countLabel ? 'true' : undefined">{{ count }}</span
          ><span v-if="countLabel" class="visually-hidden">{{ countLabel }}</span></span
        >
      </div>
      <div v-if="$slots.aside" class="popover-panel-aside"><slot name="aside" /></div>
    </header>
    <div v-if="$slots.notice" class="popover-panel-notice"><slot name="notice" /></div>
    <div class="popover-panel-body-wrap" :class="{ 'has-more': more }">
      <div ref="body" class="popover-panel-body" data-panel-body data-test="popover-panel-body">
        <slot />
      </div>
    </div>
    <footer v-if="$slots.footer" class="popover-panel-foot"><slot name="footer" /></footer>
  </section>
</template>

<style scoped>
.popover-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.popover-panel-head {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 12px 14px 10px;
}

.popover-panel-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.popover-panel-heading {
  font-size: var(--text-md);
  font-weight: var(--weight-heading);
  letter-spacing: normal;
  line-height: var(--leading-body);
}

.popover-panel-count {
  padding: 1px 8px;
  border-radius: var(--radius-full);
  background: var(--color-amber-bg);
  color: var(--color-amber);
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  font-variant-numeric: tabular-nums;
}

.popover-panel-aside {
  flex: none;
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.popover-panel-notice {
  flex: none;
  padding: 0 14px 10px;
}

.popover-panel-body-wrap {
  position: relative;
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-height: 0;
  border-top: 1px solid var(--color-border);
}

.popover-panel-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

/* The list goes on below: a fade at the bottom edge. It never takes a click. */
.popover-panel-body-wrap.has-more::after {
  content: '';
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  height: 40px;
  background: linear-gradient(to bottom, transparent, var(--color-surface));
  pointer-events: none;
}

.popover-panel-foot {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 10px;
  border-top: 1px solid var(--color-border);
  background: var(--color-panel-foot);
}
</style>
