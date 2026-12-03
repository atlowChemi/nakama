<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import FilterChips from '@nakama/ui/chips/FilterChips.vue';
import { computed, useTemplateRef } from 'vue';

import { sessionsErrorText } from '../home/projects';
import AgentsListRow from './AgentsListRow.vue';
import { EMPTY_FILTER, FILTERS, liveText } from './list';
import { type AgentsList, useRevealSelected } from './useAgentsList';

const props = defineProps<{ list: AgentsList }>();

const { filter, chips, rows, live, selected, any, loading, error } = props.list;

/** Puts the picked chip in effect; the chips are {@link FILTERS}, so it is always one of them. */
function pick(id: string): void {
  const picked = FILTERS.find((chip) => chip.id === id);
  if (picked) filter.value = picked.id;
}

/** What the list says with no row to show: no session at all, or none under the chip. */
const empty = computed(() => (any.value ? EMPTY_FILTER[filter.value] : EMPTY_FILTER.all));

// A deep link (Home, a notification, the popover) selects a row that may be far down the list.
useRevealSelected(useTemplateRef<HTMLElement>('rowList'), selected, loading);
</script>

<template>
  <!-- PRD 08 FR-1 and FR-2: the heading with the live count, the filter chips, and the rows. -->
  <section class="agents-list" aria-labelledby="agents-heading" data-test="agents-list">
    <header class="agents-list-head">
      <h1 id="agents-heading">Agents</h1>
      <span v-if="!loading && !error" class="agents-list-live" data-test="agents-live">{{
        liveText(live)
      }}</span>
    </header>
    <p v-if="error" class="agents-list-error" role="alert" data-test="agents-error">
      {{ sessionsErrorText(error) }}
    </p>
    <template v-else-if="!loading">
      <FilterChips :chips :selected="filter" label="Filter sessions by status" @pick="pick" />
      <ul v-if="rows.length > 0" ref="rowList" class="agents-list-rows" data-test="agent-rows">
        <AgentsListRow
          v-for="row in rows"
          :key="row.id"
          :row
          :selected="row.id === selected"
          :data-id="row.id"
        />
      </ul>
      <EmptyState v-else :title="empty.title" :hint="empty.hint" data-test="agents-empty" />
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

.agents-list-error {
  padding: 0 6px;
  color: var(--color-muted);
}
</style>
