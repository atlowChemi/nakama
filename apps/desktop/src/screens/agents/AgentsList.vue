<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import FilterChips from '@nakama/ui/chips/FilterChips.vue';
import { useRovingFocus } from '@nakama/ui/focus/useRovingFocus';
import { computed, useTemplateRef } from 'vue';

import { sessionsErrorText } from '../home/projects';
import AgentsListRow from './AgentsListRow.vue';
import { EMPTY_FILTER, FILTERS, liveText, moreEndedText } from './list';
import { type AgentsList, useHeldRows, useRevealSelected } from './useAgentsList';

const props = defineProps<{ list: AgentsList }>();

const { filter, hidden, showMore, live, selected, any, loading, error } = props.list;
const heading = useTemplateRef<HTMLElement>('heading');
const rowList = useTemplateRef<HTMLElement>('rowList');
const { items, chips, hold } = useHeldRows(props.list, useTemplateRef<HTMLElement>('section'));

// One tab stop for the rows, Up and Down between them (as the sidebar). A focused row that moved
// when the hold ended keeps focus; when it left, focus goes to the row in its place, else the
// heading (PRD 07 FR-8, as Home's Needs you cards).
const roving = useRovingFocus(rowList, {
  rows: '[data-test="agent-row"]',
  key: (row) => row.dataset['id'],
  // Return on a row: the roving focus takes the key, so follow the link here.
  onActivate: (index) =>
    rowList.value?.querySelectorAll<HTMLElement>('[data-test="agent-row"]')[index]?.click(),
  onEmptied: () => heading.value?.focus(),
});

/** Puts the picked chip in effect; the chips are {@link FILTERS}, so it is always one of them. */
function pick(id: string): void {
  const picked = FILTERS.find((chip) => chip.id === id);
  if (picked) filter.value = picked.id;
}

/** What the list says with no row to show: no session at all, or none under the chip. */
const empty = computed(() => (any.value ? EMPTY_FILTER[filter.value] : EMPTY_FILTER.all));

// A deep link (Home, a notification, the popover) selects a row that may be far down the list.
useRevealSelected(rowList, selected, loading);
</script>

<template>
  <!-- PRD 08 FR-1 and FR-2: the heading with the live count, the filter chips, and the rows. -->
  <!-- While the pointer or focus is here, rows hold their places (FR-8). -->
  <section
    ref="section"
    class="agents-list"
    aria-labelledby="agents-heading"
    data-test="agents-list"
    @pointerenter="hold.onPointer"
    @pointermove="hold.onPointer"
    @pointerleave="hold.onPointer"
    @focusin="hold.onFocus"
    @focusout="hold.onFocus"
  >
    <header class="agents-list-head">
      <h1 id="agents-heading" ref="heading" tabindex="-1">Agents</h1>
      <span v-if="!loading && !error" class="agents-list-live" data-test="agents-live">{{
        liveText(live)
      }}</span>
    </header>
    <p v-if="error" class="agents-list-error" role="alert" data-test="agents-error">
      {{ sessionsErrorText(error) }}
    </p>
    <template v-else-if="!loading">
      <FilterChips :chips :selected="filter" label="Filter sessions by status" @pick="pick" />
      <!-- Kept in the document when empty, so the roving focus sees its last row go. -->
      <ul
        v-show="items.length > 0"
        ref="rowList"
        class="agents-list-rows"
        data-test="agent-rows"
        @keydown="roving.onKeydown"
        @focusin="roving.onFocusin"
        @focusout="roving.onFocusout"
      >
        <AgentsListRow
          v-for="item in items"
          :key="item.row.id"
          :row="item.row"
          :left="item.left"
          :selected="item.row.id === selected"
        />
      </ul>
      <EmptyState
        v-if="items.length === 0"
        :title="empty.title"
        :hint="empty.hint"
        data-test="agents-empty"
      />
      <button
        v-if="hidden > 0"
        type="button"
        class="agents-list-more"
        data-test="agents-more"
        @click="showMore"
      >
        {{ moreEndedText(hidden) }}
      </button>
    </template>
  </section>
</template>

<style scoped>
.agents-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 20px 12px;
}

.agents-list-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  padding: 0 6px;
}

.agents-list-head h1 {
  font-size: var(--text-lg);
  letter-spacing: var(--tracking-snug);
}

.agents-list-head h1:focus {
  outline: none;
}

.agents-list-head h1:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

.agents-list-live {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.agents-list :deep(.filter-chips) {
  padding: 0 6px;
}

.agents-list-rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

/* Drawn 36 px tall, as every button (Q31), with a 44 px hit area from a transparent ::before 4 px
   above and below its border. */
.agents-list-more {
  position: relative;
  align-self: flex-start;
  flex: none;
  height: 36px;
  margin: 4px 6px;
  padding: 0 10px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-surface);
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-xs);
  white-space: nowrap;
}

.agents-list-more::before {
  content: '';
  position: absolute;
  inset: -5px -1px;
}

.agents-list-more:hover {
  background: var(--color-surface-2);
}

.agents-list-error {
  padding: 0 6px;
  color: var(--color-muted);
}
</style>
