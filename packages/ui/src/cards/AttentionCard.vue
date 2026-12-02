<script setup lang="ts">
import StatusDot from '../status/StatusDot.vue';

defineProps<{
  /** What waits on you, such as "Permission" or "Question": the card's label, in amber. */
  kind: string;
}>();
</script>

<template>
  <!-- Something an agent waits on you for: its kind and wait time, then where it comes from (the
       `context` slot, with the card's heading), the ask (default slot), the answers (`actions`)
       and a last line (`footer`). Other attributes (data-test) go to the card itself. -->
  <article class="attention-card">
    <header class="attention-card-head">
      <span class="attention-card-kind" data-test="attention-kind">
        <StatusDot status="needs_you" decorative />{{ kind }}
      </span>
      <span v-if="$slots.time" class="attention-card-time" data-test="attention-time"
        ><slot name="time"
      /></span>
    </header>
    <div v-if="$slots.context" class="attention-card-context"><slot name="context" /></div>
    <div class="attention-card-body"><slot /></div>
    <div v-if="$slots.actions" class="attention-card-actions"><slot name="actions" /></div>
    <footer v-if="$slots.footer" class="attention-card-footer"><slot name="footer" /></footer>
  </article>
</template>

<style scoped>
.attention-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  height: 100%;
  padding: 14px 16px 10px;
  border: 1px solid var(--color-amber-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.attention-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  font-size: var(--text-xs);
}

.attention-card-kind {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 2px 8px;
  border-radius: var(--radius-full);
  background: var(--color-amber-bg);
  color: var(--color-amber);
  font-weight: var(--weight-semibold);
  --status-dot-size: 6px;
}

.attention-card-time {
  color: var(--color-muted);
}

.attention-card-context,
.attention-card-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

/* Answers wrap onto more lines rather than overflow; rows are apart enough for each button's
   44 px hit area (Q31), which reaches 5 px above and below it. */
.attention-card-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 8px;
  padding-block: 5px;
}

/* The last line sits at the bottom, so cards side by side line up. */
.attention-card-footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0 12px;
  margin-top: auto;
  color: var(--color-muted);
  font-size: var(--text-xs);
}
</style>
