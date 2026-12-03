<script setup lang="ts">
withDefaults(
  defineProps<{
    /** What the figure is, such as "Tokens". */
    label: string;
    /** The figure as shown ("2.4M"); null while it is not known, shown as a dash. */
    value?: string | null;
  }>(),
  { value: null },
);
</script>

<template>
  <!-- A small figure with its label, as the Agents board's session usage shows them. Without a
       value it keeps its place with a dash, which screen readers hear as "not available". -->
  <div class="stat-tile" data-test="stat-tile">
    <span class="stat-tile-label">{{ label }}</span>
    <span v-if="value !== null" class="stat-tile-value" data-test="stat-tile-value">{{
      value
    }}</span>
    <span v-else class="stat-tile-value stat-tile-value--none" data-test="stat-tile-value"
      ><span aria-hidden="true">—</span><span class="visually-hidden">not available</span></span
    >
  </div>
</template>

<style scoped>
.stat-tile {
  display: flex;
  flex-direction: column;
  min-width: 0;
  padding: 10px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.stat-tile-label {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.stat-tile-value {
  overflow-wrap: anywhere;
  font-family: var(--font-mono);
  font-weight: var(--weight-semibold);
  font-variant-numeric: tabular-nums;
}

.stat-tile-value--none {
  color: var(--color-subtle);
}
</style>
