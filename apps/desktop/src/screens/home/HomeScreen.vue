<script setup lang="ts">
import { computed } from 'vue';

import NeedsSection from './NeedsSection.vue';
import type { ConnectionState } from './projects';
import ProjectsSection from './ProjectsSection.vue';
import SummaryCounts from './SummaryCounts.vue';
import { provideHomeSessions } from './useHomeSessions';
import { useHomeSummary } from './useHomeSummary';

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

const sessions = provideHomeSessions();
const summary = useHomeSummary(sessions);
const { sessions: list, loading, error } = sessions;
/**
 * The line and the counts show once there are sessions to count (PRD 07 FR-7): before the first
 * one, a row of zeros says nothing, and Projects' empty state says what to do. When the sessions
 * cannot be read, Projects says why.
 */
const counted = computed(() => !loading.value && error.value === null && list.value.length > 0);
</script>

<template>
  <div class="home">
    <!-- PRD 07 FR-1. The search field that opens the ⌘K palette joins with SHL-6; until then it
         is absent rather than a disabled field (AC-4). -->
    <header class="home-header">
      <h1>Home</h1>
      <p v-if="counted" class="home-line" data-test="home-line">{{ summary.line }}</p>
    </header>
    <!-- Always present, so screen readers hear the notice when it appears. -->
    <div role="status" class="home-live">
      <div v-if="notice" class="home-notice" data-test="home-notice">
        <p>{{ notice }}</p>
        <button type="button" class="btn" @click="emit('dismissNotice')">Dismiss</button>
      </div>
    </div>
    <SummaryCounts v-if="counted" :summary />
    <!-- Like the counts, absent until there are sessions; then it shows every wait, or says
         nothing needs you. -->
    <NeedsSection v-if="counted" />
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

.home-header {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.home-line {
  color: var(--color-muted);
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
