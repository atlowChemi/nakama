<script setup lang="ts">
import CodeBlock from '@nakama/ui/blocks/CodeBlock.vue';
import AttentionCard from '@nakama/ui/cards/AttentionCard.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useId } from 'vue';

import type { PermissionChoice } from '../../bindings';
import {
  decidableId,
  DECIDED_LABEL,
  DECISIONS,
  keepsDecisions,
  type PermissionReply,
  replyNote,
} from '../../replies/permissions';
import {
  OTHER,
  OTHER_EMPTY,
  OTHER_FIELD,
  OTHER_SEND,
  OTHER_TOO_LONG,
  picksOptions,
  questionNote,
  type QuestionReply,
  sentLabel,
} from '../../replies/questions';
import { useOtherAnswer } from '../../replies/useOtherAnswer';
import { HELD_MESSAGE_ASK, KIND_LABEL, mcpFormText, MULTI_SELECT_HINT } from '../home/needs';
import type { PendingAsk } from './pending';

const props = withDefaults(
  defineProps<{
    ask: PendingAsk;
    /** Who asks, as the card's heading: "Claude is asking". */
    asker: string;
    /** The app the session runs in, named where the card says to answer there; null if unknown. */
    launcher: string | null;
    /** How a permission can be answered from here (RPL-2b); without one, only in the session. */
    reply?: PermissionReply;
    /** How a question can be answered from here (RPL-5); without one, only in the session. */
    answer?: QuestionReply;
  }>(),
  { reply: () => ({ state: 'session' }), answer: () => ({ state: 'session' }) },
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
  if (props.ask.kind === 'permission') return replyNote(props.reply, props.launcher);
  if (props.ask.kind === 'question') return questionNote(props.answer, props.launcher);
  return null;
});
/** What was chosen or sent here, beside the buttons. */
const decidedLabel = computed(() => {
  if (props.ask.kind === 'permission' && props.reply.state === 'decided')
    return DECIDED_LABEL[props.reply.choice];
  if (props.ask.kind === 'question' && props.answer.state === 'sent')
    return sentLabel(props.answer.option);
  return null;
});
/**
 * Allow once and Deny while Nakama holds the request. Once a choice was made here or came too
 * late, they stay, inert, so focus on one is not lost; the note says what happened. Never on a
 * question (HKH-3) or a held message (Q86).
 */
const decisions = computed(() => props.ask.kind === 'permission' && keepsDecisions(props.reply));
/** The decisions do nothing: a choice is on its way or made, or the request is no longer held. */
const inert = computed(() => decidableId(props.reply) === null);
/** A question's options send the picked one (RPL-5); otherwise they only show (FR-15). */
const picks = computed(() => props.ask.kind === 'question' && picksOptions(props.answer));
/** The options do nothing: answered in the session only, or one is on its way or was sent. */
const optionsInert = computed(() => !picks.value || props.answer.state === 'sending');
const hasActions = computed(
  () => decisions.value || (props.ask.kind === 'question' && props.ask.options.length > 0),
);

function onDecide(choice: PermissionChoice): void {
  if (!inert.value) emit('decide', choice);
}

function onAnswer(option: string): void {
  if (!optionsInert.value) emit('answer', option);
}

/** "Other" (Q84): a held `AskUserQuestion` also takes the user's own words, as on Home. */
const {
  otherOpen,
  otherText,
  otherId,
  otherLimitId,
  otherEmptyId,
  otherBlank,
  offersOther,
  otherTooLong,
  wordsInert,
  onOther,
  onSendWords,
  onWordsKeydown,
} = useOtherAnswer({
  wait: () => props.ask,
  question: () => (props.ask.kind === 'question' ? props.ask : null),
  reply: () => props.answer,
  inert: () => optionsInert.value,
  send: (text) => emit('answerInWords', text),
});

/** A button's description: its option's tooltip, if any, then the note. */
function describedBy(tooltip: string | undefined): string {
  return tooltip ? `${tooltip} ${noteId}` : noteId;
}
</script>

<template>
  <!-- PRD 08 FR-5: what the session waits on, after its conversation, as Home's card for the wait
       says it, answered in place with PRD 09: Allow once and Deny on a permission Nakama holds
       (RPL-2b), and an end-of-turn question's options (RPL-5). Buttons that cannot be used are
       aria-disabled (focusable, so their explanation is read) and do nothing. A held message is
       approved in the session: it has no buttons (Q86). -->
  <AttentionCard
    :kind="KIND_LABEL[ask.kind]"
    class="pending-ask"
    data-test="pending-ask"
    :data-kind="ask.kind"
  >
    <template #time>
      <span class="visually-hidden">Waiting for </span
      ><RelativeTime :since-us="ask.sinceUs" data-test="pending-ask-time" />
    </template>
    <template #context>
      <h3 class="pending-ask-asker" data-test="pending-ask-asker">{{ asker }}</h3>
    </template>

    <template v-if="ask.kind === 'permission'">
      <p class="pending-ask-ask" data-test="pending-ask-ask">{{ ask.ask }}</p>
      <CodeBlock
        v-if="ask.summary"
        :code="ask.summary"
        :lang="ask.lang"
        data-test="pending-ask-summary"
      />
      <p v-else-if="ask.message" class="pending-ask-text" data-test="pending-ask-message">
        {{ ask.message }}
      </p>
    </template>
    <template v-else-if="ask.kind === 'question'">
      <p v-if="ask.mcpServer" class="pending-ask-hint" data-test="pending-ask-form">
        {{ mcpFormText(ask.mcpServer) }}
      </p>
      <p class="pending-ask-text" data-test="pending-ask-question">{{ ask.question }}</p>
      <p v-if="ask.multiSelect && ask.options.length > 0" class="pending-ask-hint">
        {{ MULTI_SELECT_HINT }}
      </p>
    </template>
    <p v-else class="pending-ask-ask" data-test="pending-ask-held">{{ HELD_MESSAGE_ASK }}</p>

    <template v-if="hasActions" #actions>
      <template v-if="decisions">
        <!-- RPL-2b: Nakama holds the request, so these answer it. While one is on its way, and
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
          data-test="pending-ask-action"
          :data-choice="decision.choice"
          @click="onDecide(decision.choice)"
        >
          {{ decision.label }}
        </button>
      </template>
      <template v-else-if="ask.kind === 'question'">
        <Tooltip
          v-for="(option, index) in ask.options"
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
            data-test="pending-ask-action"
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
          data-test="pending-ask-other"
          @click="onOther"
        >
          {{ OTHER }}
        </button>
      </template>
      <!-- Once chosen or sent, beside the buttons, which stay, inert, so focus is not lost. -->
      <span v-if="decidedLabel" class="pending-ask-decided" data-test="pending-ask-decided">
        {{ decidedLabel }}
      </span>
      <form
        v-if="offersOther && otherOpen"
        :id="otherId"
        class="pending-ask-words"
        data-test="pending-ask-words"
        @submit.prevent="onSendWords"
      >
        <textarea
          ref="wordsField"
          v-model="otherText"
          class="pending-ask-words-field"
          rows="2"
          :aria-label="OTHER_FIELD"
          :placeholder="OTHER_FIELD"
          :readonly="optionsInert"
          :aria-invalid="otherTooLong || undefined"
          :aria-describedby="otherTooLong ? `${otherLimitId} ${noteId}` : noteId"
          data-test="pending-ask-words-field"
          @keydown="onWordsKeydown"
        />
        <button
          type="submit"
          class="btn btn-primary"
          :aria-disabled="wordsInert || undefined"
          :aria-describedby="otherBlank ? `${otherEmptyId} ${noteId}` : noteId"
          data-test="pending-ask-words-send"
        >
          {{ OTHER_SEND }}
        </button>
        <span v-if="otherBlank" :id="otherEmptyId" class="visually-hidden">{{ OTHER_EMPTY }}</span>
        <p
          v-if="otherTooLong"
          :id="otherLimitId"
          class="pending-ask-words-limit"
          data-test="pending-ask-words-limit"
        >
          {{ OTHER_TOO_LONG }}
        </p>
      </form>
    </template>

    <!-- A live region from the start, so what happened to a choice is read out where focus
         already is. A held message says where it is approved itself. -->
    <template v-if="note !== null" #footer>
      <p :id="noteId" class="pending-ask-note" role="status" data-test="pending-ask-note">
        <span v-if="decidedLabel" class="visually-hidden">{{ decidedLabel }}. </span>{{ note }}
      </p>
    </template>
  </AttentionCard>
</template>

<style scoped>
/* Q31: a short label ("No") still gets a 44 px wide target. */
.btn {
  min-width: 44px;
}

.pending-ask {
  height: auto;
}

.pending-ask-asker {
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
}

.pending-ask-ask {
  font-weight: var(--weight-medium);
  overflow-wrap: anywhere;
}

/* Agent text in full, its own line breaks kept. */
.pending-ask-text {
  overflow-wrap: anywhere;
  white-space: pre-line;
}

.pending-ask-hint {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

/* "Other": the field takes its own line under the options. */
.pending-ask-words {
  display: flex;
  flex: 1 1 100%;
  flex-wrap: wrap;
  align-items: flex-end;
  gap: 8px;
}

.pending-ask-words-field {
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

.pending-ask-words-field::placeholder {
  color: var(--color-subtle);
}

.pending-ask-words-limit {
  flex-basis: 100%;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

/* What was chosen here, beside the buttons. */
.pending-ask-decided {
  display: inline-flex;
  align-items: center;
  min-height: 32px;
  font-weight: var(--weight-medium);
}

.pending-ask-note {
  padding-block: 4px;
}
</style>
