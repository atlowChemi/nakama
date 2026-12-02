<script setup lang="ts">
withDefaults(
  defineProps<{
    title: string;
    hint: string;
    /** A second, quieter line. */
    note?: string | null;
    /**
     * `empty`: nothing to show here yet (a dashed outline). `notice`: something to know about,
     * shown above content (a solid one).
     */
    tone?: 'empty' | 'notice';
    /** `status` for a block that appears while the user is on the screen, so it is announced. */
    role?: 'status' | null;
  }>(),
  { note: null, tone: 'empty', role: null },
);
</script>

<template>
  <!-- A block in place of content: what is (not) here and what to do. The action slot takes a
       button. Other attributes (data-test) go to the block itself. -->
  <div class="empty-state" :class="`empty-state--${tone}`" :role="role ?? undefined">
    <p class="empty-state-title">{{ title }}</p>
    <p class="empty-state-hint">{{ hint }}</p>
    <p v-if="note" class="empty-state-note" data-test="empty-state-note">{{ note }}</p>
    <div v-if="$slots.action" class="empty-state-action"><slot name="action" /></div>
  </div>
</template>

<style scoped>
.empty-state {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 20px;
  border: 1px dashed var(--color-border);
  border-radius: var(--radius-lg);
}

.empty-state--notice {
  border-style: solid;
}

.empty-state-title {
  font-weight: var(--weight-semibold);
}

.empty-state-hint {
  color: var(--color-muted);
}

.empty-state-note {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.empty-state-action {
  align-self: flex-start;
  margin-top: 8px;
}
</style>
