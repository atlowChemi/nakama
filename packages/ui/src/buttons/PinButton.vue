<script setup lang="ts">
import Tooltip from '../tooltip/Tooltip.vue';

defineProps<{
  /** Whether the thing is pinned: the pin is drawn filled. */
  pinned: boolean;
  /**
   * What the button does, which names it and is its tooltip: "Pin alpha" or "Unpin alpha". It
   * changes with the state, so no `aria-pressed` (that would say the state twice).
   */
  label: string;
}>();

const emit = defineEmits<{ toggle: [] }>();
</script>

<template>
  <Tooltip v-slot="tip" :text="label" mode="label">
    <button
      :ref="tip.trigger"
      v-bind="tip.attrs"
      type="button"
      class="pin-button"
      :class="{ 'pin-button--on': pinned }"
      data-test="pin-button"
      @click="emit('toggle')"
    >
      <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" focusable="false">
        <path class="pin-head" d="M9 3.5h6l-1 6 3.5 4h-11l3.5-4z" />
        <path d="M12 13.5V21" />
      </svg>
    </button>
  </Tooltip>
</template>

<style scoped>
/* An icon button drawn 36 px square, as the design's buttons are, with a 44 px hit area (Q31)
   from a transparent ::before 4 px past each edge. */
.pin-button {
  position: relative;
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 36px;
  height: 36px;
  padding: 0;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-subtle);
}

.pin-button::before {
  content: '';
  position: absolute;
  inset: -4px;
}

.pin-button:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
}

.pin-button--on {
  color: var(--color-text);
}

svg {
  fill: none;
  stroke: currentcolor;
  stroke-width: 1.75;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.pin-button--on .pin-head {
  fill: currentcolor;
}
</style>
