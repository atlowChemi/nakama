<script setup lang="ts">
import MarkReadButton from '@nakama/ui/buttons/MarkReadButton.vue';
import StatusPill from '@nakama/ui/status/StatusPill.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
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

const unread = computed(() => props.row.display === 'unread');
const heading = useTemplateRef<HTMLElement>('heading');
// Mark as read goes once the session is read: focus moves to the heading, not to the page.
useFocusAfterRead(unread, useTemplateRef<{ $el: Element }>('markButton'), heading);
</script>

<template>
  <!-- PRD 08 FR-9 and FR-2a: the open session's title, then its project, the tool when it is not
       Claude Code, the app that launched it and its mode; the status pill with the time in status.
       An Unread session offers Mark as read (SHL-D2 board). Session strings are agent output,
       shown as text only. -->
  <header class="conversation-header" data-test="conversation-header">
    <div class="conversation-header-text">
      <h2
        id="conversation-heading"
        ref="heading"
        tabindex="-1"
        class="conversation-header-title"
        data-test="conversation-title"
      >
        {{ row.title }}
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
    </div>
    <p v-if="error" class="conversation-header-error" role="alert" data-test="mark-read-error">
      {{ error }}
    </p>
  </header>
</template>

<style scoped>
.conversation-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.conversation-header-text {
  display: flex;
  flex: 1 1 16rem;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.conversation-header-title {
  overflow-wrap: anywhere;
  font-size: var(--text-lg);
}

.conversation-header-title:focus {
  outline: none;
}

.conversation-header-title:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

/* Project, tool and launcher in the quiet colour, as the rows' meta line. */
.conversation-header-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  min-width: 0;
  color: var(--color-subtle);
  font-size: var(--text-xs);
  overflow-wrap: anywhere;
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
