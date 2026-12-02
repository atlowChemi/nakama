<script setup lang="ts">
withDefaults(
  defineProps<{
    /** What is marked read, such as a session's title: added to the name screen readers hear. */
    subject?: string | null;
  }>(),
  { subject: null },
);

const emit = defineEmits<{ mark: [] }>();
</script>

<template>
  <!-- Its name starts with the visible label (WCAG 2.5.3), then says which item it marks. -->
  <button
    type="button"
    class="mark-read"
    :aria-label="subject ? `Mark as read: ${subject}` : undefined"
    data-test="mark-read"
    @click="emit('mark')"
  >
    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true" focusable="false">
      <path d="M5 12.5l4.5 4.5L19 7.5" /></svg
    >Mark as read
  </button>
</template>

<style scoped>
/* Drawn 36 px tall, as every button (Q31, PRD 06 FR-15), with a 44 px hit area from a transparent
   ::before 4 px above and below its border (inset counts from inside the 1 px border). */
.mark-read {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
  height: 36px;
  padding: 0 10px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-surface);
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-xs);
  white-space: nowrap;
}

.mark-read::before {
  content: '';
  position: absolute;
  inset: -5px -1px;
}

.mark-read:hover {
  background: var(--color-surface-2);
}

svg {
  fill: none;
  stroke: currentcolor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
</style>
