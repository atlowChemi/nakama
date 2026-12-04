<script setup lang="ts">
import CodeLine from '@nakama/ui/blocks/CodeLine.vue';
import { useFitsOneLine } from '@nakama/ui/layout/useFitsOneLine';
import AttentionRow from '@nakama/ui/rows/AttentionRow.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useTemplateRef } from 'vue';

import {
  answerInText,
  HELD_MESSAGE_ASK,
  KIND_LABEL,
  PERMISSION_ACTIONS,
  type PopoverRow,
} from './rows';

const props = defineProps<{
  row: PopoverRow;
  /** The note at the top that says why the buttons cannot be used yet: each button points to it. */
  noteId: string;
}>();

const emit = defineEmits<{
  /** Open the row's session in the window. */
  open: [];
}>();

/** The disabled buttons: a permission's, or a question's own options. */
const inline = computed<readonly string[]>(() => {
  if (props.row.kind === 'permission') return PERMISSION_ACTIONS;
  if (props.row.kind === 'held_message') return [];
  return props.row.answers.mode === 'inline' ? props.row.answers.options : [];
});

/** A question's options fit beside Open on one line (SHL-D1); else one "Choose in Nakama". */
const measure = useTemplateRef<HTMLElement>('measure');
const box = useTemplateRef<HTMLElement>('box');
const fits = useFitsOneLine(measure, box);

const choose = computed<string | null>(() => {
  const { row } = props;
  if (row.kind !== 'question') return null;
  if (row.answers.mode === 'choose') return row.answers.label;
  if (row.answers.mode === 'inline' && !fits.value) return row.answers.fallback;
  return null;
});
const showInline = computed(() => props.row.kind === 'permission' || choose.value === null);

const tip = computed(() => answerInText(props.row.launcher));

function describedBy(tooltip: string | undefined): string {
  return tooltip ? `${tooltip} ${props.noteId}` : props.noteId;
}

function onOpen(event: MouseEvent): void {
  event.preventDefault();
  emit('open');
}
</script>

<template>
  <!-- One wait (SHL-D1): kind and wait time, project, tool label and launcher, the title, the ask,
       and its answers. Until replies (RPL-2, RPL-5) the answers are aria-disabled: focusable, so
       their tooltip and the note are read, and they do nothing. -->
  <AttentionRow
    :kind="KIND_LABEL[row.kind]"
    :title="row.title"
    :href="row.href"
    :open-hint="`${row.title} in Nakama`"
    :level="2"
    data-row
    data-test="popover-row"
    :data-kind="row.kind"
    @open="onOpen"
  >
    <template #time><RelativeTime :since-us="row.sinceUs" data-test="popover-row-time" /></template>
    <template #meta>
      <span class="row-project" data-test="popover-row-project">{{ row.project }}</span>
      <ToolTag v-if="row.tool" :name="row.tool.name" :description="row.tool.description" />
      <span v-if="row.launcher" class="row-launcher" data-test="popover-row-launcher"
        ><span aria-hidden="true">· </span><span class="visually-hidden">, </span
        >{{ row.launcher }}</span
      >
    </template>

    <template v-if="row.kind === 'permission'">
      <p class="row-ask" data-test="popover-row-ask">{{ row.ask }}</p>
      <CodeLine v-if="row.summary" :code="row.summary" data-test="popover-row-summary" />
      <Tooltip
        v-else-if="row.message"
        v-slot="message"
        :text="row.message"
        mode="redundant"
        only-when-truncated
      >
        <p :ref="message.trigger" class="row-text" data-test="popover-row-message">
          {{ row.message }}
        </p>
      </Tooltip>
    </template>
    <p v-else-if="row.kind === 'held_message'" class="row-text" data-test="popover-row-ask">
      {{ HELD_MESSAGE_ASK }}
    </p>
    <Tooltip v-else v-slot="question" :text="row.question" mode="redundant" only-when-truncated>
      <p :ref="question.trigger" class="row-text" data-test="popover-row-question">
        {{ row.question }}
      </p>
    </Tooltip>

    <template #actions>
      <div ref="box" class="row-answers">
        <template v-if="showInline">
          <Tooltip
            v-for="(label, index) in inline"
            :key="`${index}:${label}`"
            v-slot="button"
            :text="tip"
          >
            <button
              :ref="button.trigger"
              type="button"
              class="btn btn-sm"
              :class="{
                'btn-primary': row.kind === 'permission' && label === PERMISSION_ACTIONS[0],
              }"
              aria-disabled="true"
              :aria-describedby="describedBy(button.attrs['aria-describedby'])"
              data-test="popover-row-answer"
            >
              {{ label }}
            </button>
          </Tooltip>
        </template>
        <button
          v-else-if="choose"
          type="button"
          class="btn btn-sm"
          data-test="popover-row-choose"
          @click="emit('open')"
        >
          {{ choose }}
        </button>
        <!-- The options on one line, out of sight, to tell whether they fit (useFitsOneLine). -->
        <div
          v-if="row.kind === 'question' && row.answers.mode === 'inline'"
          ref="measure"
          class="row-answers-measure"
          aria-hidden="true"
          inert
        >
          <span
            v-for="(label, index) in row.answers.options"
            :key="`${index}:${label}`"
            class="btn btn-sm"
            >{{ label }}</span
          >
        </div>
      </div>
    </template>
  </AttentionRow>
</template>

<style scoped>
.row-project {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.row-launcher {
  flex: none;
  white-space: nowrap;
}

.row-ask {
  color: var(--color-muted);
  font-size: var(--text-xs);
  overflow-wrap: anywhere;
}

/* The question (or the agent's message) on up to two lines; the tooltip holds the rest. */
.row-text {
  display: -webkit-box;
  overflow: hidden;
  color: var(--color-muted);
  font-size: var(--text-sm);
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
}

.row-answers {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  gap: 14px 6px;
  width: 100%;
  min-width: 0;
}

.row-answers-measure {
  position: absolute;
  top: 0;
  left: 0;
  display: flex;
  gap: 6px;
  width: max-content;
  visibility: hidden;
  pointer-events: none;
}
</style>
