<script setup lang="ts">
import { type StatusProps, useStatusAppearance } from './status';
import StatusDot from './StatusDot.vue';

const props = defineProps<StatusProps>();

const appearance = useStatusAppearance(props);
</script>

<template>
  <!-- The default slot follows the label, for what the pill adds to it: "Needs you · 4m". -->
  <span class="pill" :class="`pill--${appearance.tone}`">
    <StatusDot :status="status" :unread="unread" decorative />{{ appearance.label }}<slot />
  </span>
</template>

<style scoped>
.pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 2px 8px;
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  white-space: nowrap;
}

.pill--needs-you {
  background: var(--color-amber-bg);
  color: var(--color-amber);
}

.pill--working {
  background: var(--color-blue-bg);
  color: var(--color-blue);
}

.pill--idle {
  background: var(--color-idle-bg);
  color: var(--color-muted);
}

/* SHL-D2: neutral text on the idle tint, so no status hue is borrowed. */
.pill--unread {
  background: var(--color-idle-bg);
  color: var(--color-text);
}

/* SHL-D2: outlined, not filled, so it recedes behind live sessions. */
.pill--ended {
  padding: 1px 7px;
  border: 1px solid var(--color-border);
  color: var(--color-muted);
}
</style>
