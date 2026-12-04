<script setup lang="ts">
import CodeLine from '@nakama/ui/blocks/CodeLine.vue';
import { useFitsOneLine } from '@nakama/ui/layout/useFitsOneLine';
import AttentionRow from '@nakama/ui/rows/AttentionRow.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useId, useTemplateRef } from 'vue';

import type { PermissionChoice } from '../bindings';
import {
  decidableId,
  DECIDED_LABEL,
  DECISIONS,
  keepsDecisions,
  type PermissionReply,
  replyNote,
} from '../replies/permissions';
import { picksOptions, questionNote, type QuestionReply, sentLabel } from '../replies/questions';
import { answerInText, HELD_MESSAGE_ASK, KIND_LABEL, type PopoverRow } from './rows';

const props = withDefaults(
  defineProps<{
    row: PopoverRow;
    /** The note at the top that says why a question's buttons cannot be used yet. */
    noteId: string;
    /** How a permission can be answered from here (RPL-2); without one, only in the session. */
    reply?: PermissionReply;
    /** How a question can be answered from here (RPL-5); without one, only in the session. */
    answer?: QuestionReply;
  }>(),
  { reply: () => ({ state: 'session' }), answer: () => ({ state: 'session' }) },
);

const emit = defineEmits<{
  /** Open the row's session in the window. */
  open: [];
  /** Allow once or Deny was chosen on a permission Nakama holds. */
  decide: [choice: PermissionChoice];
  /** A question's option was picked, to send to the session. */
  answer: [option: string];
}>();

/** A question's buttons: its own options. */
const inline = computed<readonly string[]>(() =>
  props.row.kind === 'question' && props.row.answers.mode === 'inline'
    ? props.row.answers.options
    : [],
);

/** A permission's line beside its buttons: the session asks too, or what happened. */
const replyNoteId = useId();
const decidedLabel = computed(() =>
  props.reply.state === 'decided' ? DECIDED_LABEL[props.reply.choice] : null,
);
/** Once a choice was made here or came too late the buttons stay, inert, so focus is not lost. */
const decisions = computed(() => props.row.kind === 'permission' && keepsDecisions(props.reply));
const inert = computed(() => decidableId(props.reply) === null);
const permissionNote = computed(() => replyNote(props.reply, props.row.launcher));

function onDecide(choice: PermissionChoice): void {
  if (!inert.value) emit('decide', choice);
}

/** An end-of-turn question's options send the picked one (RPL-5); others only show (FR-15). */
const picks = computed(() => props.row.kind === 'question' && picksOptions(props.answer));
const answerSending = computed(() => props.answer.state === 'sending');
const sentOption = computed(() =>
  props.row.kind === 'question' && props.answer.state === 'sent'
    ? sentLabel(props.answer.option)
    : null,
);

function onAnswer(option: string): void {
  if (picks.value && !answerSending.value) emit('answer', option);
}

/** Whether the options answer from here, or did: they point to the line beside them. */
const answersHere = computed(() => picks.value || props.answer.state !== 'session');

/** An option's description: what a pick does or did, or why it cannot be used and where to answer. */
function optionDescribedBy(tooltip: string | undefined): string {
  return answersHere.value ? replyNoteId : describedBy(tooltip);
}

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
/** Once one was sent the options stay, inert, so focus on one is not lost. */
const showInline = computed(() => props.row.kind === 'question' && choose.value === null);

/**
 * A question's line beside its options, once it can be answered here: what a pick does, or what
 * happened. Not beside "Choose in Nakama", which answers in the window.
 */
const answerNote = computed(() =>
  props.row.kind === 'question' &&
  (showInline.value || sentOption.value !== null) &&
  answersHere.value
    ? questionNote(props.answer, props.row.launcher)
    : null,
);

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
      <CodeLine
        v-if="row.summary"
        :code="row.summary"
        :lang="row.lang"
        data-test="popover-row-summary"
      />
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
        <template v-if="row.kind === 'permission'">
          <!-- RPL-2: Nakama holds the request, so these answer it; aria-disabled while one is on
               its way and once one was chosen. Each points to the line beside them, a live
               region from the start. -->
          <template v-if="decisions">
            <button
              v-for="(decision, index) in DECISIONS"
              :key="decision.choice"
              type="button"
              class="btn btn-sm"
              :class="{ 'btn-primary': index === 0 }"
              :aria-disabled="inert || undefined"
              :aria-describedby="replyNoteId"
              data-test="popover-row-decision"
              :data-choice="decision.choice"
              @click="onDecide(decision.choice)"
            >
              {{ decision.label }}
            </button>
          </template>
          <span v-if="decidedLabel" class="row-decided" data-test="popover-row-decided">{{
            decidedLabel
          }}</span>
          <span
            :id="replyNoteId"
            class="row-reply-note"
            role="status"
            data-test="popover-row-reply-note"
            ><span v-if="decidedLabel" class="visually-hidden">{{ decidedLabel }}. </span
            >{{ permissionNote }}</span
          >
        </template>
        <!-- RPL-5: an end-of-turn question's options send the picked one, and point to the line
             beside them; once one was sent they stay, aria-disabled, with what was sent beside
             them. Other questions' options only show, aria-disabled, with a tooltip and the note
             at the top saying where to answer (FR-15). -->
        <template v-else-if="showInline">
          <Tooltip
            v-for="(label, index) in inline"
            :key="`${index}:${label}`"
            v-slot="button"
            :text="tip"
            :disabled="answersHere"
          >
            <button
              :ref="button.trigger"
              type="button"
              class="btn btn-sm"
              :class="{ 'btn-primary': picks && index === 0 }"
              :aria-disabled="!picks || answerSending || undefined"
              :aria-describedby="optionDescribedBy(button.attrs['aria-describedby'])"
              data-test="popover-row-answer"
              :data-option="label"
              @click="onAnswer(label)"
            >
              {{ label }}
            </button>
          </Tooltip>
          <span v-if="sentOption" class="row-decided" data-test="popover-row-sent">{{
            sentOption
          }}</span>
        </template>
        <span v-else-if="sentOption" class="row-decided" data-test="popover-row-sent">{{
          sentOption
        }}</span>
        <button
          v-else-if="choose"
          type="button"
          class="btn btn-sm"
          data-test="popover-row-choose"
          @click="emit('open')"
        >
          {{ choose }}
        </button>
        <span
          v-if="answerNote"
          :id="replyNoteId"
          class="row-reply-note"
          role="status"
          data-test="popover-row-answer-note"
          ><span v-if="sentOption" class="visually-hidden">{{ sentOption }}. </span
          >{{ answerNote }}</span
        >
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

.row-decided {
  display: inline-flex;
  align-items: center;
  min-height: 32px;
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
}

/* Beside the buttons, or alone: the session asks too, or what happened. */
.row-reply-note {
  display: inline-flex;
  align-items: center;
  min-height: 32px;
  color: var(--color-muted);
  font-size: var(--text-xs);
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
