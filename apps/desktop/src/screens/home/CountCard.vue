<script setup lang="ts">
import type { SessionStatus } from '../../bindings';
import StatusDot from '../../components/status/StatusDot.vue';

defineProps<{
  /** The status counted; sets the dot. */
  status: SessionStatus;
  /** The card's label, such as "Needs you". */
  label: string;
  count: number;
  /** Tinted amber: something waits on you. */
  alert?: boolean;
}>();
</script>

<template>
  <li class="count" :class="{ 'count--alert': alert }">
    <p class="count-label">
      <StatusDot :status decorative />
      <span data-test="count-label">{{ label }}</span>
    </p>
    <p class="count-figure" data-test="count-figure">{{ count }}</p>
    <!-- The sub-line: longest wait, what is running, or ended today. -->
    <p class="count-sub" data-test="count-sub"><slot /></p>
  </li>
</template>

<style scoped>
.count {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 14px 16px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.count--alert {
  border-color: var(--color-amber-border);
  background: var(--color-amber-bg);
}

.count-label {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--color-muted);
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  --status-dot-size: 8px;
}

.count-figure {
  font-size: var(--text-3xl);
  font-variant-numeric: tabular-nums;
  font-weight: var(--weight-heading);
  letter-spacing: var(--tracking-tight);
  line-height: 1.2;
}

.count--alert .count-figure {
  color: var(--color-amber);
}

.count-sub {
  min-width: 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
  /* A sub-line wraps inside the card, breaking a word only when nothing else fits. */
  overflow-wrap: anywhere;
}
</style>
