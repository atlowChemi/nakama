<script setup lang="ts">
import type { DetailItem } from './details';

defineProps<{
  /** The facts, in order. */
  items: readonly DetailItem[];
}>();

defineSlots<{
  /** What an item shows, when its value is more than text (a live time): its value by default. */
  value?: (props: { item: DetailItem }) => unknown;
}>();
</script>

<template>
  <!-- Facts as label and value pairs, as on the Agents board's details rail: labels in the quiet
       colour, values wrapping anywhere so a long path never widens the column. -->
  <dl class="detail-list" data-test="detail-list">
    <template v-for="item in items" :key="item.id">
      <dt class="detail-list-label" :data-id="item.id">{{ item.label }}</dt>
      <dd class="detail-list-value" :data-id="item.id" data-test="detail-value">
        <slot name="value" :item>{{ item.value }}</slot>
      </dd>
    </template>
  </dl>
</template>

<style scoped>
.detail-list {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 8px 14px;
  margin: 0;
  font-size: var(--text-sm);
}

.detail-list-label {
  color: var(--color-subtle);
}

.detail-list-value {
  margin: 0;
  overflow-wrap: anywhere;
}
</style>
