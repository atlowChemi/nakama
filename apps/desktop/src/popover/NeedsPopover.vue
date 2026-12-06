<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import PopoverPanel from '@nakama/ui/panels/PopoverPanel.vue';
import CollapseList from '@nakama/ui/rows/CollapseList.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import { useId, useTemplateRef } from 'vue';

import type { PermissionChoice, SessionsError } from '../bindings';
import type { PermissionReply } from '../replies/permissions';
import type { QuestionReply } from '../replies/questions';
import type { ConnectionState } from '../screens/home/projects';
import { sessionsErrorText } from '../screens/home/projects';
import PopoverMark from './PopoverMark.vue';
import PopoverRow from './PopoverRow.vue';
import type { QuestionRow, PopoverRow as Row } from './rows';
import {
  countLabel,
  NOT_CONNECTED,
  NOTHING_NEEDS_YOU,
  OLDEST,
  OPEN_NAKAMA,
  QUIT_NAKAMA,
  REPLY_NOTE,
  showsReplyNote,
} from './rows';
import { usePopoverFocus } from './usePopoverFocus';

const props = withDefaults(
  defineProps<{
    /** One row per wait, oldest first. */
    rows: readonly Row[];
    /** The menu bar's number. */
    count: number;
    /** What is working and idle, under the empty state. */
    quiet: string;
    connection: ConnectionState;
    error?: SessionsError | null;
    /** True until the sessions are first listed: nothing is said about them yet. */
    loading?: boolean;
    /** How a permission row can be answered (RPL-2); without it, only in the session. */
    replyOf?: ((row: Row) => PermissionReply) | null;
    /** How a question row can be answered (RPL-5); without it, only in the session. */
    answerOf?: ((row: Row) => QuestionReply) | null;
  }>(),
  { error: null, loading: false, replyOf: null, answerOf: null },
);

const emit = defineEmits<{
  open: [row: Row];
  decide: [row: Row, choice: PermissionChoice];
  answer: [row: Row, option: string];
  openApp: [];
  connect: [];
  quit: [];
}>();

const noteId = useId();

function questionReply(row: QuestionRow): QuestionReply {
  return props.answerOf ? props.answerOf(row) : { state: 'session' };
}
const list = useTemplateRef<HTMLElement>('list');
const panel = useTemplateRef<HTMLElement>('panel');
const { onKeydown, onFocusin, onFocusout, focusStart } = usePopoverFocus(list, panel, {
  activate: (index) => {
    const row = props.rows[index];
    if (row) emit('open', row);
  },
});

defineExpose({
  /** Focus on the first row (or the first button when there is none), the list scrolled to it. */
  focusStart,
});
</script>

<template>
  <!-- The menu bar popover (PRD 06 FR-5, SHL-D1): the Needs you list, oldest first. -->
  <div ref="panel" class="needs-popover" data-test="needs-popover">
    <PopoverPanel
      title="Needs you"
      :count="count > 0 ? count : null"
      :count-label="countLabel(count)"
    >
      <template v-if="rows.length > 0" #aside
        ><span data-test="popover-oldest"
          >{{ OLDEST }} <RelativeTime :since-us="rows[0]!.sinceUs" /></span
      ></template>
      <template v-if="showsReplyNote(rows, questionReply)" #notice>
        <p :id="noteId" class="popover-note" data-test="popover-note">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            aria-hidden="true"
          >
            <circle cx="12" cy="12" r="9" />
            <path d="M12 11v5M12 8h.01" />
          </svg>
          <span>{{ REPLY_NOTE }}</span>
        </p>
      </template>

      <div class="popover-content">
        <p v-if="error" class="popover-error" role="alert" data-test="popover-error">
          {{ sessionsErrorText(error) }}
        </p>
        <div
          v-else-if="rows.length > 0"
          ref="list"
          @keydown="onKeydown"
          @focusin="onFocusin"
          @focusout="onFocusout"
        >
          <CollapseList label="Sessions that need you" data-test="popover-rows">
            <li v-for="row in rows" :key="row.id">
              <PopoverRow
                :row
                :note-id="noteId"
                :reply="row.kind === 'permission' && replyOf ? replyOf(row) : undefined"
                @open="emit('open', row)"
                :answer="row.kind === 'question' ? questionReply(row) : undefined"
                @decide="(choice) => emit('decide', row, choice)"
                @answer="(option) => emit('answer', row, option)"
              />
            </li>
          </CollapseList>
        </div>
        <EmptyState
          v-else-if="!loading && connection === 'none'"
          tone="plain"
          :title="NOT_CONNECTED.title"
          :hint="NOT_CONNECTED.hint"
          data-test="popover-not-connected"
        >
          <template #icon><PopoverMark /></template>
          <template #action>
            <button
              type="button"
              class="btn btn-primary"
              data-test="popover-connect"
              @click="emit('connect')"
            >
              {{ NOT_CONNECTED.action }}
            </button>
          </template>
        </EmptyState>
        <EmptyState
          v-else-if="!loading"
          tone="plain"
          :title="NOTHING_NEEDS_YOU"
          :hint="quiet"
          data-test="popover-empty"
        >
          <template #icon><PopoverMark /></template>
        </EmptyState>
      </div>

      <template #footer>
        <button
          type="button"
          class="popover-foot-button"
          aria-keyshortcuts="Meta+O"
          data-test="popover-open-app"
          @click="emit('openApp')"
        >
          {{ OPEN_NAKAMA }} <kbd aria-hidden="true">⌘O</kbd>
        </button>
        <button
          type="button"
          class="popover-foot-button popover-foot-button--quiet"
          data-test="popover-quit"
          @click="emit('quit')"
        >
          {{ QUIT_NAKAMA }}
        </button>
      </template>
    </PopoverPanel>
  </div>
</template>

<style scoped>
.needs-popover {
  height: 100%;
}

.popover-note {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  background: var(--color-idle-bg);
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.popover-note svg {
  flex: none;
  margin-top: 2px;
}

.popover-error {
  padding: 16px 14px;
  color: var(--color-muted);
}

.popover-foot-button {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  min-height: 32px;
  padding: 0 10px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-text);
  font-size: var(--text-sm);
}

/* Q31: drawn 32 px tall as on the board, with a 44 px hit area. */
.popover-foot-button::before {
  content: '';
  position: absolute;
  inset: -6px 0;
}

.popover-foot-button:hover {
  background: var(--color-surface-2);
}

.popover-foot-button--quiet {
  color: var(--color-muted);
}

.popover-foot-button kbd {
  color: var(--color-subtle);
}
</style>
