<script setup lang="ts">
import MarkReadButton from '@nakama/ui/buttons/MarkReadButton.vue';
import StatusPill from '@nakama/ui/status/StatusPill.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useTemplateRef } from 'vue';

import type { SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import {
  childrenLabel,
  hiddenEndedText,
  rowStatus,
  type SessionNode,
  sessionHref,
  sessionMeta,
  sessionTitle,
  startedFromText,
  toolLabel,
  worktreeLabel,
} from './projects';
import { useFocusAfterRead } from './useMarkRead';

const props = defineProps<{ node: SessionNode }>();

/** The user asked to mark a session read: this row's, or one nested under it. */
const emit = defineEmits<{ markRead: [session: SessionSummary] }>();

const session = computed(() => props.node.session);
const title = computed(() => sessionTitle(session.value));
const meta = computed(() => sessionMeta(session.value));
const href = computed(() => sessionHref(session.value.key));
const worktree = computed(() => worktreeLabel(session.value));
const tool = computed(() => toolLabel(session.value));
const unread = computed(() => rowStatus(session.value) === 'unread');
/** The meta line as shown: the tool when it is not Claude Code, the worktree, then the activity. */
const metaLine = computed(() =>
  [tool.value?.name, worktree.value?.text, meta.value].filter(Boolean).join(' · '),
);

// Marked read, the button goes; focus moves to the row's link rather than drop to the page.
useFocusAfterRead(
  unread,
  useTemplateRef<{ $el: Element }>('mark'),
  useTemplateRef<HTMLAnchorElement>('link'),
);
</script>

<template>
  <li>
    <!-- Mark as read is a button of its own after the row's link, so Tab reaches it; it takes
         the place of the time while the row is hovered or has focus (SHL-D2). -->
    <div class="row" :class="{ 'row--unread': unread }" data-test="session-line">
      <a ref="link" class="row-link" :href="href" data-test="session-row">
        <StatusPill class="row-status" :status="session.status" :unread="session.unread" />
        <span class="row-text">
          <!-- Text cut off with an ellipsis shows in full in a tooltip; screen readers already
             get it in full, so the tooltips are hidden from them. -->
          <Tooltip v-slot="tip" :text="title" mode="redundant" only-when-truncated on-focus-within>
            <span
              :ref="tip.trigger"
              class="row-title"
              :class="{ 'row-title--unread': unread }"
              data-test="session-title"
              >{{ title }}</span
            >
          </Tooltip>
          <span v-if="node.parentTitle" class="visually-hidden" data-test="session-parent"
            >{{ startedFromText(node.parentTitle) }}.</span
          >
          <Tooltip
            v-if="node.startedFrom"
            v-slot="tip"
            :text="startedFromText(node.startedFrom)"
            mode="redundant"
            only-when-truncated
          >
            <span :ref="tip.trigger" class="row-origin" data-test="session-started-from">{{
              startedFromText(node.startedFrom)
            }}</span>
          </Tooltip>
          <Tooltip v-slot="line" :text="metaLine" mode="redundant" only-when-truncated>
            <span :ref="line.trigger" class="row-meta" data-test="session-meta-line">
              <ToolTag v-if="tool" :name="tool.name" :description="tool.description" />
              <Tooltip v-if="worktree" v-slot="tip" :text="worktree.description" mode="redundant">
                <span :ref="tip.trigger" class="row-worktree mono" data-test="session-worktree"
                  ><span class="visually-hidden">{{ worktree.description }}</span
                  ><span aria-hidden="true">{{ worktree.text }}</span></span
                >
              </Tooltip>
              <span data-test="session-meta">{{ meta }}</span>
            </span>
          </Tooltip>
        </span>
        <RelativeTime
          v-if="!unread"
          class="row-time"
          :since-us="session.status_since"
          data-test="session-time"
        />
      </a>
      <span v-if="unread" class="row-end">
        <!-- Unread rows sort by their newest message, so they show how long ago it came. -->
        <RelativeTime
          class="row-time"
          :since-us="session.last_message_at ?? session.status_since"
          data-test="session-time"
        />
        <MarkReadButton
          ref="mark"
          class="row-mark"
          :subject="title"
          @mark="emit('markRead', session)"
        />
      </span>
    </div>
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
        @mark-read="emit('markRead', $event)"
      />
    </ul>
    <p v-if="node.hiddenEnded > 0" class="row-more" data-test="session-more">
      {{ hiddenEndedText(node.hiddenEnded) }}
    </p>
  </li>
</template>

<style scoped>
/* A row: its link, then on an Unread row the time and Mark as read in one place. */
.row {
  display: flex;
  align-items: center;
  border-radius: var(--radius-sm);
}

.row:hover {
  /* The tool tag is filled with this surface: on a hovered row it takes the card's instead. */
  --tool-tag-bg: var(--color-surface);
  background: var(--color-surface-2);
}

/* Rows as on the Home board: pill column, title over meta, time in status on the right. */
.row-link {
  display: grid;
  flex: 1;
  grid-template-columns: 104px minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  min-width: 0;
  /* Q31: every control's hit area is at least 44 px. Two lines of text make a row that tall
     anyway; the minimum holds it there. */
  min-height: 44px;
  padding: 4px 10px;
  border-radius: var(--radius-sm);
  color: var(--color-text);
  text-decoration: none;
}

.row-link:hover {
  text-decoration-line: none;
}

.row--unread .row-link {
  grid-template-columns: 104px minmax(0, 1fr);
}

/* The time and Mark as read share one place; the button shows while the row is hovered or has
   focus, and stays in the tab order (it is only transparent), so Tab reaches it from the link. */
.row-end {
  display: grid;
  flex: none;
  place-items: center end;
  padding-inline: 10px;
}

.row-end > * {
  grid-area: 1 / 1;
}

.row-mark {
  opacity: 0;
}

.row:is(:hover, :focus-within) .row-mark {
  opacity: 1;
}

.row:is(:hover, :focus-within) .row-end .row-time {
  visibility: hidden;
}

/* Unread: a semibold title as well as the pill (SHL-D2). */
.row-title--unread {
  font-weight: var(--weight-semibold);
}

/* The tool, when it is not Claude Code: a filled tag before the worktree's outlined one. */
.row-meta :deep(.tool-tag) {
  margin-inline-end: 6px;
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
