<script setup lang="ts">
import { computed } from 'vue';

import type { SessionSummary } from '../../bindings';
import StatusPill from '../../components/status/StatusPill.vue';
import RelativeTime from '../../components/time/RelativeTime.vue';
import { sessionHref, sessionMeta, sessionTitle, worktreeLabel } from './projects';

const props = defineProps<{ session: SessionSummary }>();

const title = computed(() => sessionTitle(props.session));
const meta = computed(() => sessionMeta(props.session));
const href = computed(() => sessionHref(props.session.key));
const worktree = computed(() => worktreeLabel(props.session));
</script>

<template>
  <li>
    <a class="row" :href="href" data-test="session-row">
      <StatusPill class="row-status" :status="session.status" />
      <span class="row-text">
        <span class="row-title" data-test="session-title">{{ title }}</span>
        <span class="row-meta">
          <span
            v-if="worktree"
            class="row-worktree mono"
            :title="worktree.description"
            data-test="session-worktree"
            ><span class="visually-hidden">{{ worktree.description }}</span
            ><span aria-hidden="true">{{ worktree.text }}</span></span
          ><span data-test="session-meta">{{ meta }}</span>
        </span>
      </span>
      <RelativeTime class="row-time" :since-us="session.status_since" data-test="session-time" />
    </a>
  </li>
</template>

<style scoped>
/* Rows as on the Home board: pill column, title over meta, time in status on the right. */
.row {
  display: grid;
  grid-template-columns: 104px minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  /* Q31 is open: 36 px targets, as FND-4's buttons. Two lines of text make rows taller anyway. */
  min-height: 36px;
  padding: 4px 10px;
  border-radius: var(--radius-sm);
  color: var(--color-text);
  text-decoration: none;
}

.row:hover {
  background: var(--color-surface-2);
  text-decoration-line: none;
}

.row-status {
  justify-self: start;
}

.row-text {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.row-title,
.row-meta {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* The worktree, so sessions in one repository's worktrees can be told apart. */
.row-worktree {
  margin-inline-end: 6px;
  padding: 0 4px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xs);
  font-size: var(--text-2xs);
}

.row-meta,
.row-time {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}
</style>
