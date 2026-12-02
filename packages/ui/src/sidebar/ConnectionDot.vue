<script setup lang="ts">
import type { SourceShape, SourceTone } from './connection';

defineProps<{ tone: SourceTone; shape: SourceShape }>();
</script>

<template>
  <!-- Decorative: the line's text names the state. -->
  <span
    class="cdot"
    :class="[`cdot--${shape}`, `cdot-tone--${tone}`]"
    aria-hidden="true"
    :data-tone="tone"
    :data-shape="shape"
    data-test="connection-dot"
  ></span>
</template>

<style scoped>
/*
 * A connection's state as a dot, in the session dots' language: solid when connected, a ring
 * around a dot when it needs attention, a hollow ring when not connected, a dash when unknown.
 * Shapes use currentColor only, so they stay distinct in grayscale; tones meet 3:1 (non-text) on
 * the sidebar in both themes (tests/tokens.test.ts).
 */
.cdot {
  position: relative;
  display: inline-block;
  flex: none;
  width: 10px;
  height: 10px;
  border-radius: var(--radius-full);
}

.cdot--solid {
  background: currentColor;
}

.cdot--ring {
  border: 2px solid currentColor;
}

.cdot--ring-dot {
  border: 2px solid currentColor;
}

.cdot--ring-dot::after {
  position: absolute;
  inset: 1px;
  border-radius: inherit;
  background: currentColor;
  content: '';
}

.cdot--dash {
  height: 2px;
  border-radius: 1px;
  background: currentColor;
}

.cdot-tone--connected {
  color: var(--color-green);
}

.cdot-tone--attention {
  color: var(--color-amber);
}

.cdot-tone--off {
  color: var(--color-muted);
}
</style>
