<script setup lang="ts">
import CodeBlock from '@nakama/ui/blocks/CodeBlock.vue';
import AttentionCard from '@nakama/ui/cards/AttentionCard.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, nextTick, ref, useId, useTemplateRef, watch } from 'vue';

import type { PermissionChoice } from '../../bindings';
import {
  decidableId,
  DECIDED_LABEL,
  DECISIONS,
  keepsDecisions,
  type PermissionReply,
  replyNote,
  waitKey,
} from '../../replies/permissions';
import {
  OTHER,
  OTHER_FIELD,
  OTHER_SEND,
  OTHER_TOO_LONG,
  picksOptions,
  questionNote,
  type QuestionReply,
  sendsWords,
  sentLabel,
  takesWords,
  tooLong,
} from '../../replies/questions';
import {
  ANSWERED,
  ANSWERED_LABEL,
  HELD_MESSAGE_ASK,
  KIND_LABEL,
  mcpFormText,
  MULTI_SELECT_HINT,
  type Need,
  OPEN_CONVERSATION,
  SUB_AGENT,
} from './needs';

const props = withDefaults(
  defineProps<{
    need: Need;
    /** Answered while the hold kept the card in place (see useNeeds): it is dimmed and says so. */
    answered?: boolean;
    /** How a permission can be answered from here (RPL-2); without one, only in the session. */
    reply?: PermissionReply;
    /** How a question can be answered from here (RPL-5); without one, only in the session. */
    answer?: QuestionReply;
  }>(),
  { answered: false, reply: () => ({ state: 'session' }), answer: () => ({ state: 'session' }) },
);

const emit = defineEmits<{
  /** Allow once or Deny was chosen on a permission Nakama holds. */
  decide: [choice: PermissionChoice];
  /** A question's option was picked, to send to the session. */
  answer: [option: string];
  /** "Other": the user's own words, to answer Claude Code's own question Nakama holds (Q84). */
  answerInWords: [text: string];
}>();

/** The explanation under the buttons, which every button points to. */
const noteId = useId();
const note = computed(() => {
  if (props.answered) return ANSWERED;
  if (props.need.kind === 'permission') return replyNote(props.reply, props.need.launcher);
  return questionNote(props.answer, props.need.launcher);
});
/** What was chosen or sent here, beside the buttons. */
const decidedLabel = computed(() => {
  if (props.need.kind === 'permission' && props.reply.state === 'decided')
    return DECIDED_LABEL[props.reply.choice];
  if (props.need.kind === 'question' && props.answer.state === 'sent')
    return sentLabel(props.answer.option);
  return null;
});
/**
 * Allow once and Deny while Nakama holds the request. Once a choice was made here or came too
 * late, or the card was answered while the hold keeps it in place, they stay, inert, so focus on
 * one is not lost; the note says what happened.
 */
const decisions = computed(
  () => props.need.kind === 'permission' && (props.answered || keepsDecisions(props.reply)),
);
/** The buttons do nothing: a choice is on its way or made, or the wait is over. */
const inert = computed(() => props.answered || decidableId(props.reply) === null);
/** A question's options send the picked one (RPL-5); otherwise they only show (FR-15). */
const picks = computed(() => props.need.kind === 'question' && picksOptions(props.answer));
/** The options do nothing: answered in the session only, one is on its way, or the wait is over. */
const optionsInert = computed(
  () => props.answered || !picks.value || props.answer.state === 'sending',
);
const hasActions = computed(
  () => decisions.value || (props.need.kind === 'question' && props.need.options.length > 0),
);

function onDecide(choice: PermissionChoice): void {
  if (!inert.value) emit('decide', choice);
}

function onAnswer(option: string): void {
  if (!optionsInert.value) emit('answer', option);
}
/**
 * "Other" (Q84, the user's decision): Claude Code's own question Nakama holds also takes the
 * user's own words, as the session's picker offers. The button opens a field; once an answer is
 * on its way or sent, both stay, inert, so focus is not lost.
 */
const otherOpen = ref(false);
const otherText = ref('');
const otherId = useId();
const otherLimitId = useId();
const wordsField = useTemplateRef<HTMLTextAreaElement>('wordsField');
const offersOther = computed(
  () =>
    props.need.kind === 'question' &&
    props.need.origin === 'ask_user_question' &&
    (otherOpen.value || takesWords(props.need, props.answer) || props.answer.state === 'sent'),
);
const otherTooLong = computed(() => tooLong(otherText.value));
/** Send does nothing: the options cannot be used, or the words are blank or too long. */
const wordsInert = computed(() => optionsInert.value || !sendsWords(otherText.value));

/**
 * The card stays when the same agent asks again (its id is the session's and agent's), so the
 * field closes and forgets its words for each new wait: they answered the last question, not
 * this one. Focus in the field moves to the "Other" button, so it is not lost.
 */
const otherButton = useTemplateRef<HTMLButtonElement>('otherButton');
watch(
  () => waitKey(props.need),
  async () => {
    const hadFocus = wordsField.value !== null && document.activeElement === wordsField.value;
    otherOpen.value = false;
    otherText.value = '';
    if (!hadFocus) return;
    await nextTick();
    otherButton.value?.focus();
  },
);

async function onOther(): Promise<void> {
  if (optionsInert.value) return;
  otherOpen.value = !otherOpen.value;
  if (!otherOpen.value) return;
  await nextTick();
  wordsField.value?.focus();
}

function onSendWords(): void {
  if (!wordsInert.value) emit('answerInWords', otherText.value);
}

/** Enter sends, as in the composer; Shift+Enter starts a new line. */
function onWordsKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  onSendWords();
}

/** A held message is approved in the session only: no buttons, so nothing to explain. */
const hasNote = computed(() => props.answered || props.need.kind !== 'held_message');

/** A button's description: its option's tooltip, if any, then why it cannot be used yet. */
function describedBy(tooltip: string | undefined): string {
  return tooltip ? `${tooltip} ${noteId}` : noteId;
}
</script>

<template>
  <!-- PRD 07 FR-3, answered in place with PRD 09: Allow once and Deny on a permission Nakama
       holds (RPL-2), and an end-of-turn question's options (RPL-5). Buttons that cannot be used
       are aria-disabled (focusable, so their explanation is read) and do nothing. -->
  <AttentionCard
    :kind="KIND_LABEL[need.kind]"
    :class="{ 'need--answered': answered }"
    data-test="need"
    :data-kind="need.kind"
    :data-answered="answered || undefined"
  >
    <!-- Answered, the wait is over: its time stops counting and says so. -->
    <template #time>
      <span v-if="answered" data-test="need-answered">{{ ANSWERED_LABEL }}</span>
      <template v-else
        ><span class="visually-hidden">Waiting for </span
        ><RelativeTime :since-us="need.sinceUs" data-test="need-time"
      /></template>
    </template>
    <template #context>
      <p class="need-where" data-test="need-where">
        <span data-test="need-project">{{ need.project }}</span>
        <!-- Beside the project, as on the SHL-D2 board: only when the tool is not Claude Code. -->
        <template v-if="need.tool"
          ><span aria-hidden="true"> · </span><span class="visually-hidden">, </span
          ><ToolTag :name="need.tool.name" :description="need.tool.description"
        /></template>
        <template v-if="need.launcher"
          ><span aria-hidden="true"> · </span><span class="visually-hidden">, </span
          ><span data-test="need-launcher">{{ need.launcher }}</span></template
        >
        <template v-if="need.subAgent"
          ><span aria-hidden="true"> · </span><span class="visually-hidden">, </span
          ><span class="need-tag" data-test="need-sub-agent">{{ SUB_AGENT }}</span></template
        >
      </p>
      <Tooltip v-slot="tip" :text="need.title" mode="redundant" only-when-truncated>
        <h3 :ref="tip.trigger" class="need-title" data-test="need-title">{{ need.title }}</h3>
      </Tooltip>
    </template>

    <template v-if="need.kind === 'permission'">
      <p class="need-ask" data-test="need-ask">{{ need.ask }}</p>
      <CodeBlock
        v-if="need.summary"
        :code="need.summary"
        :lang="need.lang"
        data-test="need-summary"
      />
      <p v-else-if="need.message" class="need-text" data-test="need-message">
        {{ need.message }}
      </p>
    </template>
    <p v-else-if="need.kind === 'held_message'" class="need-ask" data-test="need-ask">
      {{ HELD_MESSAGE_ASK }}
    </p>
    <template v-else>
      <p v-if="need.mcpServer" class="need-form" data-test="need-form">
        {{ mcpFormText(need.mcpServer) }}
      </p>
      <p class="need-text need-question" data-test="need-question">{{ need.question }}</p>
      <p v-if="need.multiSelect && need.options.length > 0" class="need-hint">
        {{ MULTI_SELECT_HINT }}
      </p>
    </template>

    <template v-if="hasActions" #actions>
      <template v-if="decisions">
        <!-- RPL-2: Nakama holds the request, so these answer it. While one is on its way, and
             once one was chosen, both are aria-disabled, so a second click sends nothing, and
             focus stays where it was. -->
        <button
          v-for="(decision, index) in DECISIONS"
          :key="decision.choice"
          type="button"
          class="btn"
          :class="{ 'btn-primary': index === 0 }"
          :aria-disabled="inert || undefined"
          :aria-describedby="noteId"
          data-test="need-action"
          :data-choice="decision.choice"
          @click="onDecide(decision.choice)"
        >
          {{ decision.label }}
        </button>
        <span v-if="decidedLabel" class="need-decided" data-test="need-decided">
          {{ decidedLabel }}
        </span>
      </template>
      <template v-else-if="need.kind === 'question'">
        <Tooltip
          v-for="(option, index) in need.options"
          :key="index"
          v-slot="tip"
          :text="option.description?.trim() ?? ''"
          :disabled="!option.description?.trim()"
        >
          <button
            :ref="tip.trigger"
            type="button"
            class="btn"
            :class="{ 'btn-primary': picks && index === 0 }"
            :aria-disabled="optionsInert || undefined"
            :aria-describedby="describedBy(tip.attrs['aria-describedby'])"
            data-test="need-action"
            :data-option="option.label"
            @click="onAnswer(option.label)"
          >
            {{ option.label }}
          </button>
        </Tooltip>
        <!-- Q84: "Other" opens a field for the user's own words, sent as typed. -->
        <button
          v-if="offersOther"
          ref="otherButton"
          type="button"
          class="btn"
          :aria-expanded="otherOpen"
          :aria-controls="otherOpen ? otherId : undefined"
          :aria-disabled="optionsInert || undefined"
          :aria-describedby="noteId"
          data-test="need-other"
          @click="onOther"
        >
          {{ OTHER }}
        </button>
        <!-- RPL-5: once sent, the options stay, inert, so focus is not lost. -->
        <span v-if="decidedLabel" class="need-decided" data-test="need-decided">
          {{ decidedLabel }}
        </span>
        <form
          v-if="offersOther && otherOpen"
          :id="otherId"
          class="need-words"
          data-test="need-words"
          @submit.prevent="onSendWords"
        >
          <textarea
            ref="wordsField"
            v-model="otherText"
            class="need-words-field"
            rows="2"
            :aria-label="OTHER_FIELD"
            :placeholder="OTHER_FIELD"
            :readonly="optionsInert"
            :aria-invalid="otherTooLong || undefined"
            :aria-describedby="otherTooLong ? `${otherLimitId} ${noteId}` : noteId"
            data-test="need-words-field"
            @keydown="onWordsKeydown"
          />
          <button
            type="submit"
            class="btn btn-primary"
            :aria-disabled="wordsInert || undefined"
            :aria-describedby="noteId"
            data-test="need-words-send"
          >
            {{ OTHER_SEND }}
          </button>
          <p
            v-if="otherTooLong"
            :id="otherLimitId"
            class="need-words-limit"
            data-test="need-words-limit"
          >
            {{ OTHER_TOO_LONG }}
          </p>
        </form>
      </template>
    </template>

    <template #footer>
      <!-- The note is a live region from the start, so what happened to a choice is read out
           where focus already is. -->
      <p v-if="hasNote" :id="noteId" class="need-note" role="status" data-test="need-note">
        <span v-if="decidedLabel" class="visually-hidden">{{ decidedLabel }}. </span>{{ note }}
      </p>
      <a :href="need.href" class="need-open" data-test="need-open"
        >{{ OPEN_CONVERSATION }}<span class="visually-hidden">: {{ need.title }}</span></a
      >
    </template>
  </AttentionCard>
</template>

<style scoped>
/* Answered while the hold keeps it in place: no longer amber, and its note says so. */
.need--answered.need--answered {
  border-color: var(--color-border);
}

/* Q31: a short label ("No") still gets a 44 px wide target; .btn's own hit area only reaches up
   and down. */
.btn {
  min-width: 44px;
}

.need-where {
  color: var(--color-muted);
  font-size: var(--text-xs);
  overflow-wrap: anywhere;
}

.need-tag {
  padding: 0 4px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xs);
  font-size: var(--text-2xs);
}

.need-title {
  overflow: hidden;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.need-ask {
  font-weight: var(--weight-medium);
  overflow-wrap: anywhere;
}

/* What was chosen here, where the buttons were. */
.need-decided {
  display: inline-flex;
  align-items: center;
  min-height: 32px;
  font-weight: var(--weight-medium);
}

/* Agent text in full, its own line breaks kept. */
.need-text {
  overflow-wrap: anywhere;
  white-space: pre-line;
}

.need-form,
.need-hint {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

/* "Other": the field takes its own line under the options. */
.need-words {
  display: flex;
  flex: 1 1 100%;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 8px;
}

.need-words-field {
  flex: 1 1 12rem;
  min-height: 44px;
  max-height: 160px;
  padding: 6px 8px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: transparent;
  line-height: var(--leading-body);
  resize: vertical;
}

.need-words-field::placeholder {
  color: var(--color-subtle);
}

.need-words-limit {
  flex-basis: 100%;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.need-note {
  flex: 1 1 12rem;
  padding-block: 4px;
}

/* Q31: a 44 px tall target, drawn as a text link. */
.need-open {
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
}
</style>
