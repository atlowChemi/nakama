<script setup lang="ts">
import { useTemplateRef } from 'vue';

import type { FilterChip } from './chips';
import { useFocusInPlace } from './useFocusInPlace';

const props = defineProps<{
  /** The chips, in order. */
  chips: readonly FilterChip[];
  /** The chip in effect. */
  selected: string;
  /** What the group filters, for assistive technology, such as "Filter sessions". */
  label: string;
}>();

const emit = defineEmits<{ pick: [id: string] }>();

// A chip that goes while it has focus hands focus to the chip in its place.
useFocusInPlace(useTemplateRef<HTMLElement>('group'), () => props.chips.map((chip) => chip.id));
</script>

<template>
  <!-- Toggle buttons, one pressed at a time (the Agents board's chips). Each says its count, so a
       screen reader hears "Needs you 3" as on screen. -->
  <div ref="group" class="filter-chips" role="group" :aria-label="label" data-test="filter-chips">
    <button
      v-for="chip in chips"
      :key="chip.id"
      type="button"
      class="filter-chip"
      :aria-pressed="chip.id === selected ? 'true' : 'false'"
      :data-chip="chip.id"
      :data-id="chip.id"
      data-test="filter-chip"
      @click="emit('pick', chip.id)"
    >
      {{ chip.label }}
      <span class="filter-chip-count" data-test="filter-chip-count">{{ chip.count }}</span>
    </button>
  </div>
</template>

<style scoped>
/* Rows 8 px apart, so the hit areas of chips in wrapped rows never overlap. */
.filter-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 6px;
}

/* Drawn 36 px tall, as every button (Q31, PRD 06 FR-15), with a 44 px hit area from a transparent
   ::before 4 px above and below its border (inset counts from inside the 1 px border). */
.filter-chip {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-width: 44px;
  height: 36px;
  padding: 0 10px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-full);
  background: transparent;
  color: var(--color-muted);
  font: inherit;
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  white-space: nowrap;
}

.filter-chip::before {
  content: '';
  position: absolute;
  inset: -5px -1px;
}

.filter-chip:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
}

/* The chip in effect: filled with the text colour, as on the board. */
.filter-chip[aria-pressed='true'] {
  border-color: var(--color-text);
  background: var(--color-text);
  color: var(--color-bg);
}

.filter-chip-count {
  font-variant-numeric: tabular-nums;
}
</style>
