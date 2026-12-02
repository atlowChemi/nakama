<script setup lang="ts">
import { useId } from 'vue';

import StatusDot from '../status/StatusDot.vue';
import Tooltip from '../tooltip/Tooltip.vue';

withDefaults(
  defineProps<{
    /** What waits on you, such as "Permission" or "Question": the row's label, in amber. */
    kind: string;
    /** What the row is about, on one line: cut off with a tooltip when it does not fit. */
    title: string;
    /** Where the title and the Open link go. */
    href: string;
    /** The Open link's visible text. */
    openLabel?: string;
    /** Read after the Open link's text by assistive technology, such as "Fix login in Nakama". */
    openHint?: string;
    /** The title's heading level, one below the list's own heading. */
    level?: 2 | 3 | 4;
  }>(),
  { openLabel: 'Open', openHint: '', level: 3 },
);

const emit = defineEmits<{
  /**
   * The title or the Open link was followed, or the row clicked outside its controls. The row's
   * owner decides whether to navigate.
   */
  open: [event: MouseEvent];
}>();

/** The title names the row, so a row that takes focus is read by its title. */
const titleId = useId();

/** A click anywhere on the row but its own buttons and links opens it. */
function onClick(event: MouseEvent): void {
  if (event.target instanceof Element && event.target.closest('a, button')) return;
  emit('open', event);
}
</script>

<template>
  <!-- One thing an agent waits on you for, in a list: its kind and wait time and where it comes
       from (`time`, `meta`), the title, the ask (default slot), its answers (`actions`) and Open.
       Compact, for a narrow list such as the menu bar popover; AttentionCard is the card. Other
       attributes (data-test, tabindex) go to the row itself. -->
  <article class="attention-row" :aria-labelledby="titleId" @click="onClick">
    <div class="attention-row-head">
      <span class="attention-row-kind" data-test="attention-row-kind">
        <StatusDot status="needs_you" decorative />{{ kind
        }}<template v-if="$slots.time"
          ><span aria-hidden="true"> · </span><span class="visually-hidden">, </span
          ><slot name="time"
        /></template>
      </span>
      <span v-if="$slots.meta" class="attention-row-meta" data-test="attention-row-meta"
        ><slot name="meta"
      /></span>
    </div>
    <component :is="`h${level}`" :id="titleId" class="attention-row-title">
      <Tooltip v-slot="tip" :text="title" mode="redundant" only-when-truncated on-focus-within>
        <a
          :href
          class="attention-row-title-link"
          data-test="attention-row-title"
          @click="emit('open', $event)"
          ><span :ref="tip.trigger" class="attention-row-title-text">{{ title }}</span></a
        >
      </Tooltip>
    </component>
    <div class="attention-row-ask"><slot /></div>
    <div class="attention-row-foot">
      <div class="attention-row-actions" data-test="attention-row-actions">
        <slot name="actions" />
      </div>
      <a
        :href
        class="attention-row-open"
        data-test="attention-row-open"
        @click="emit('open', $event)"
        >{{ openLabel }}<span v-if="openHint" class="visually-hidden">{{ ` ${openHint}` }}</span
        ><svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          aria-hidden="true"
        >
          <path d="M5 12h14M13 6l6 6-6 6" /></svg
      ></a>
    </div>
  </article>
</template>

<style scoped>
.attention-row {
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 12px 14px;
  border-radius: var(--radius-md);
}

/* The row's own focus ring sits inside it, so the list's edges never cut it off. */
.attention-row:focus-visible {
  outline-offset: -2px;
}

.attention-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-width: 0;
  font-size: var(--text-xs);
}

.attention-row-kind {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 2px 8px;
  border-radius: var(--radius-full);
  background: var(--color-amber-bg);
  color: var(--color-amber);
  font-weight: var(--weight-semibold);
  font-variant-numeric: tabular-nums;
  --status-dot-size: 7px;
}

.attention-row-meta {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--color-muted);
}

.attention-row-title {
  min-width: 0;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
}

/* Q31: the line is 20 px; the hit area reaches 12 px above and below it, onto text, never onto
   another control. */
.attention-row-title-link {
  position: relative;
  display: block;
  min-width: 44px;
  text-decoration: none;
}

.attention-row-title-link::before {
  content: '';
  position: absolute;
  inset: -12px 0;
}

.attention-row-title-text {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.attention-row-ask {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.attention-row-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

/* Takes the room beside Open, so what goes in it can tell how much room it has. */
.attention-row-actions {
  display: flex;
  flex: 1 1 auto;
  flex-wrap: wrap;
  gap: 14px 6px;
  min-width: 0;
}

/* Drawn 32 px tall as on the board, with Q31's 44 px hit area. */
.attention-row-open {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  min-width: 44px;
  min-height: 32px;
  padding: 0 4px;
  color: var(--color-muted);
  font-size: var(--text-xs);
  text-decoration: none;
}

.attention-row-open::before {
  content: '';
  position: absolute;
  inset: -6px 0;
}
</style>
