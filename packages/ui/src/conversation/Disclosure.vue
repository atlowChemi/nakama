<script setup lang="ts">
import { useId } from 'vue';

withDefaults(
  defineProps<{
    /** Whether the body shows. The parent keeps it, so it survives the item being re-rendered. */
    expanded: boolean;
    /** How it is drawn: `row` is a one-line row (a tool call), `quiet` a muted label (thinking). */
    variant?: 'row' | 'quiet';
  }>(),
  { variant: 'row' },
);

const emit = defineEmits<{ 'update:expanded': [expanded: boolean] }>();

defineSlots<{
  /** The one line that stays when collapsed: the button's content. */
  summary(): unknown;
  /** What expanding shows. */
  default(): unknown;
}>();

const body = useId();
</script>

<template>
  <!-- One line that expands to more, by click, Return or Space (a real button with
       aria-expanded). Other attributes (data-test) go to the wrapper. -->
  <div class="disclosure" :class="[`disclosure--${variant}`, { 'disclosure--open': expanded }]">
    <button
      type="button"
      class="disclosure-toggle"
      :aria-expanded="expanded"
      :aria-controls="body"
      @click="emit('update:expanded', !expanded)"
    >
      <svg
        class="disclosure-chevron"
        viewBox="0 0 16 16"
        width="12"
        height="12"
        aria-hidden="true"
        focusable="false"
      >
        <path d="M6 4l4 4-4 4" />
      </svg>
      <span class="disclosure-summary"><slot name="summary" /></span>
    </button>
    <div v-if="expanded" :id="body" class="disclosure-body"><slot /></div>
  </div>
</template>

<style scoped>
.disclosure {
  min-width: 0;
}

.disclosure--row {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-surface);
}

.disclosure-toggle {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 44px;
  padding: 0 10px;
  border: 0;
  border-radius: inherit;
  background: none;
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-sm);
  text-align: start;
  cursor: pointer;
}

.disclosure--quiet .disclosure-toggle {
  width: auto;
  padding: 0 4px;
  color: var(--color-muted);
}

.disclosure-toggle:hover {
  background: var(--color-surface-2);
}

.disclosure-toggle:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: -2px;
}

.disclosure-chevron {
  flex: none;
  fill: none;
  stroke: currentcolor;
  stroke-width: 1.75;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: rotate var(--duration-fast) var(--ease-standard);
}

.disclosure--open .disclosure-chevron {
  rotate: 90deg;
}

.disclosure-summary {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.disclosure--row .disclosure-body {
  padding: 0 10px 10px;
}

.disclosure--quiet .disclosure-body {
  padding: 4px 0 0 24px;
  color: var(--color-muted);
}

@media (prefers-reduced-motion: reduce) {
  .disclosure-chevron {
    transition: none;
  }
}
</style>
