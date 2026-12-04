<script setup lang="ts">
defineProps<{
  /** What happened at this point, such as "Interrupted" or "Conversation compacted". */
  label: string;
}>();

defineSlots<{
  /** More under the divider, such as the compaction summary in a disclosure. */
  default?(): unknown;
}>();
</script>

<template>
  <!-- A point in the conversation rather than a message: its label as text, between two drawn
       rules, and what the slot adds under it. The label is read like any line of the
       conversation. Other attributes (data-test) go to the wrapper. -->
  <div class="conversation-point">
    <p class="conversation-divider">{{ label }}</p>
    <div v-if="$slots.default" class="conversation-divider-more"><slot /></div>
  </div>
</template>

<style scoped>
.conversation-divider {
  display: flex;
  margin: 0;
  align-items: center;
  gap: 10px;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.conversation-divider::before,
.conversation-divider::after {
  flex: 1;
  border-block-start: 1px solid var(--color-border);
  content: '';
}

.conversation-divider-more {
  margin-block-start: 4px;
}
</style>
