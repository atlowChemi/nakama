<script setup lang="ts">
withDefaults(
  defineProps<{
    title: string;
    hint: string;
    /** A second, quieter line. */
    note?: string | null;
    /**
     * `empty`: nothing to show here yet (a dashed outline). `notice`: something to know about,
     * shown above content (a solid one). `plain`: the whole of a small surface, such as a popover
     * with nothing in it: centred, without an outline, under the `icon` slot's drawing.
     */
    tone?: 'empty' | 'notice' | 'plain';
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
    <div v-if="$slots.icon" class="empty-state-icon" aria-hidden="true"><slot name="icon" /></div>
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

.empty-state--plain {
  align-items: center;
  padding: 28px 24px 30px;
  border: 0;
  border-radius: 0;
  text-align: center;
}

.empty-state-icon {
  display: flex;
  margin-bottom: 6px;
  color: var(--color-subtle);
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

.empty-state--plain .empty-state-action {
  align-self: center;
  margin-top: 10px;
}

.empty-state--plain .empty-state-hint {
  font-size: var(--text-xs);
}
</style>
