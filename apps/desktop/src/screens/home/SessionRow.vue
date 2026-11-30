<script setup lang="ts">
import { computed } from 'vue';

import StatusPill from '../../components/status/StatusPill.vue';
import RelativeTime from '../../components/time/RelativeTime.vue';
import { sessionId } from '../../sessions/useSessions';
import {
  childrenLabel,
  hiddenEndedText,
  type SessionNode,
  sessionHref,
  sessionMeta,
  sessionTitle,
  startedFromText,
  worktreeLabel,
} from './projects';
import { vTruncatedTitle } from './truncatedTitle';

const props = defineProps<{ node: SessionNode }>();

const session = computed(() => props.node.session);
const title = computed(() => sessionTitle(session.value));
const meta = computed(() => sessionMeta(session.value));
const href = computed(() => sessionHref(session.value.key));
const worktree = computed(() => worktreeLabel(session.value));
</script>

<template>
  <li>
    <a class="row" :href="href" data-test="session-row">
      <StatusPill class="row-status" :status="session.status" />
      <span class="row-text">
        <!-- Text cut off with an ellipsis shows in full on hover. -->
        <span v-truncated-title="title" class="row-title" data-test="session-title">{{
          title
        }}</span>
        <span v-if="node.parentTitle" class="visually-hidden" data-test="session-parent"
          >{{ startedFromText(node.parentTitle) }}.</span
        >
        <span
          v-if="node.startedFrom"
          class="row-origin"
          v-truncated-title="startedFromText(node.startedFrom)"
          data-test="session-started-from"
          >{{ startedFromText(node.startedFrom) }}</span
        >
        <span v-truncated-title="meta" class="row-meta" data-test="session-meta-line">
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
    <ul
      v-if="node.children.length > 0"
      class="row-children"
      :aria-label="childrenLabel(title)"
      data-test="session-children"
    >
      <SessionRow
        v-for="child in node.children"
        :key="sessionId(child.session.key)"
        :node="child"
      />
    </ul>
    <p v-if="node.hiddenEnded > 0" class="row-more" data-test="session-more">
      {{ hiddenEndedText(node.hiddenEnded) }}
    </p>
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

/* The session that started this one, when it is in another project card. */
.row-origin {
  overflow: hidden;
  color: var(--color-subtle);
  font-size: var(--text-xs);
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Sessions this one started, indented under it with a guide line. */
.row-children {
  margin: 0 0 0 20px;
  padding: 0 0 0 6px;
  border-inline-start: 1px solid var(--color-border);
  list-style: none;
}

/* Lines up with the nested rows' titles: indent, guide, row padding, pill column and gap. */
.row-more {
  margin: 0 0 4px;
  padding-inline-start: calc(20px + 7px + 10px + 104px + 10px);
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.row-meta,
.row-time {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}
</style>
