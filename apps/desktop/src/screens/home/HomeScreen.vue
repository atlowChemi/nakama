<script setup lang="ts">
import type { ConnectionState } from './projects';
import ProjectsSection from './ProjectsSection.vue';

withDefaults(
  defineProps<{
    /** Whether Claude Code is connected to Nakama. */
    connection?: ConnectionState;
    /** A short message after Connect or Disconnect; null for none. */
    notice?: string | null;
  }>(),
  { connection: 'unknown', notice: null },
);

const emit = defineEmits<{ connect: []; dismissNotice: [] }>();
</script>

<template>
  <div class="home">
    <!-- HOM-2 adds the summary line and search field to this header. -->
    <header class="home-header">
      <h1>Home</h1>
    </header>
    <!-- Always present, so screen readers hear the notice when it appears. -->
    <div role="status" class="home-live">
      <div v-if="notice" class="home-notice" data-test="home-notice">
        <p>{{ notice }}</p>
        <button type="button" class="btn" @click="emit('dismissNotice')">Dismiss</button>
      </div>
    </div>
    <ProjectsSection :connection @connect="emit('connect')" />
  </div>
</template>

<style scoped>
.home {
  display: flex;
  flex-direction: column;
  gap: 28px;
  min-width: 0;
  padding: 28px 32px 48px;
}

.home-live:empty {
  display: none;
}

.home-notice {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 16px;
  padding: 10px 12px 10px 16px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
  font-size: var(--text-sm);
}

/* Narrow windows (PRD 07 AC-6): less padding, so cards keep their width. */
@media (max-width: 600px) {
  .home {
    padding: 20px 16px 32px;
  }
}
</style>
