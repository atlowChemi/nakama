<script setup lang="ts">
import { type StatusProps, useStatusAppearance } from './status';

const props = defineProps<
  StatusProps & {
    /** Names the dot for assistive technology when no label is shown beside it. */
    label?: string;
  }
>();

const appearance = useStatusAppearance(props);
</script>

<template>
  <span
    class="dot"
    :class="[`dot--${appearance.shape}`, `dot-tone--${appearance.tone}`]"
    :role="label ? 'img' : undefined"
    :aria-label="label"
    :aria-hidden="label ? undefined : 'true'"
    :data-shape="appearance.shape"
  ></span>
</template>

<style scoped>
/*
 * Shapes use currentColor only, so each one stays distinct in grayscale; the tone classes below set
 * the color. Size with --status-dot-size on a parent (the boards use 7 px in pills, 8 px in lists).
 */
.dot {
  position: relative;
  display: inline-block;
  flex: none;
  width: var(--status-dot-size, 7px);
  height: var(--status-dot-size, 7px);
  border-radius: var(--radius-full);
}

.dot--solid {
  background: currentColor;
}

.dot--spinning-ring {
  border: 2px solid currentColor;
  border-right-color: transparent;
  animation: dot-spin 0.9s linear infinite;
}

.dot--ring {
  border: 1.5px solid currentColor;
}

.dot--ring-dot {
  border: 1.5px solid currentColor;
}

.dot--ring-dot::after {
  position: absolute;
  inset: 1px;
  border-radius: inherit;
  background: currentColor;
  content: '';
}

.dot--dash {
  height: 2px;
  border-radius: 1px;
  background: currentColor;
}

@keyframes dot-spin {
  to {
    transform: rotate(1turn);
  }
}

/* Reduced motion: the ring stops, and its gap still sets it apart from Idle's full ring. */
@media (prefers-reduced-motion: reduce) {
  .dot--spinning-ring {
    animation: none;
  }
}

.dot-tone--needs-you {
  color: var(--color-amber);
}

.dot-tone--working {
  color: var(--color-blue);
}

.dot-tone--idle,
.dot-tone--ended {
  color: var(--color-muted);
}

.dot-tone--unread {
  color: var(--color-text);
}
</style>
