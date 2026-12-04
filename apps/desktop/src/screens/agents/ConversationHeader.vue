<script setup lang="ts">
import MarkReadButton from '@nakama/ui/buttons/MarkReadButton.vue';
import StatusPill from '@nakama/ui/status/StatusPill.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useTemplateRef } from 'vue';

import { useFocusAfterRead } from '../home/useMarkRead';
import type { AgentRow } from './list';

const props = withDefaults(
  defineProps<{
    /** The open session, as its row names it. */
    row: AgentRow;
    /** Its permission mode as the header says it ("auto mode"); null when none is known. */
    mode?: string | null;
    /** Why marking it read failed, in words; null when nothing failed. */
    error?: string | null;
  }>(),
  { mode: null, error: null },
);

const emit = defineEmits<{ mark: [] }>();

defineSlots<{
  /** Before the title: the session list's toggle (CNV-7). */
  start?(): unknown;
  /** At the end of the line: the details toggle (CNV-7). */
  end?(): unknown;
}>();

const unread = computed(() => props.row.display === 'unread');
const heading = useTemplateRef<HTMLElement>('heading');
// Mark as read goes once the session is read: focus moves to the heading, not to the page.
useFocusAfterRead(unread, useTemplateRef<{ $el: Element }>('markButton'), heading);
</script>

<template>
  <!-- PRD 08 FR-9 and FR-2a, on one line (CNV-7): the list toggle, the open session's title, then
       its project, the tool when it is not Claude Code, the app that launched it and its mode; the
       status pill with the time in status, and the details toggle. An Unread session offers Mark as
       read (SHL-D2 board). The title and the facts are cut short when the line is full; the title
       shows whole in a tooltip, the facts in the details. Session strings are agent output, shown
       as text only. -->
  <header class="conversation-header" data-test="conversation-header">
    <slot name="start" />
    <div class="conversation-header-text">
      <h2
        id="conversation-heading"
        ref="heading"
        tabindex="-1"
        class="conversation-header-title"
        data-test="conversation-title"
      >
        <Tooltip v-slot="tip" :text="row.title" mode="redundant" only-when-truncated>
          <span :ref="tip.trigger" class="conversation-header-title-text">{{ row.title }}</span>
        </Tooltip>
      </h2>
      <span class="conversation-header-meta" data-test="conversation-meta">
        <span data-test="conversation-project">{{ row.project }}</span>
        <ToolTag v-if="row.tool" :name="row.tool.name" :description="row.tool.description" />
        <span v-if="row.launcher" data-test="conversation-launcher"
          ><span aria-hidden="true">· </span><span class="visually-hidden">, </span
          >{{ row.launcher }}</span
        >
        <span v-if="mode" data-test="conversation-mode"
          ><span aria-hidden="true">· </span><span class="visually-hidden">, </span>{{ mode }}</span
        >
      </span>
    </div>
    <div class="conversation-header-end">
      <StatusPill
        :status="row.status"
        :unread="row.unread"
        :data-status="row.display"
        data-test="conversation-status"
        ><span aria-hidden="true"> · </span><span class="visually-hidden">, for </span
        ><RelativeTime :since-us="row.sinceUs"
      /></StatusPill>
      <MarkReadButton v-if="unread" ref="markButton" :subject="row.title" @mark="emit('mark')" />
      <slot name="end" />
    </div>
    <p v-if="error" class="conversation-header-error" role="alert" data-test="mark-read-error">
      {{ error }}
    </p>
  </header>
</template>

<style scoped>
/* One line: the text takes what the toggles, the pill and Mark as read leave, and is cut short. */
.conversation-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 10px;
  min-height: 56px;
  padding: 8px 12px;
  border-block-end: 1px solid var(--color-border);
}

.conversation-header-text {
  display: flex;
  flex: 1 1 12rem;
  align-items: baseline;
  gap: 10px;
  min-width: 0;
}

/* The title gives way slowly, the facts after it fast (flex-shrink 1 against 8). */
.conversation-header-title {
  flex: 0 1 auto;
  min-width: 0;
  font-size: var(--text-md);
}

.conversation-header-title-text {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conversation-header-title:focus {
  outline: none;
}

.conversation-header-title:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

/* Project, tool and launcher in the quiet colour, as the rows' meta line; they give way first. */
.conversation-header-meta {
  display: flex;
  flex: 0 8 auto;
  align-items: center;
  gap: 6px;
  min-width: 0;
  overflow: hidden;
  color: var(--color-subtle);
  font-size: var(--text-xs);
  white-space: nowrap;
}

.conversation-header-end {
  display: flex;
  flex: none;
  align-items: center;
  gap: 8px;
}

.conversation-header-error {
  flex-basis: 100%;
  color: var(--color-muted);
  font-size: var(--text-xs);
}
</style>
