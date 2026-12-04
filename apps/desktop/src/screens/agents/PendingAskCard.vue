<script setup lang="ts">
import CodeBlock from '@nakama/ui/blocks/CodeBlock.vue';
import AttentionCard from '@nakama/ui/cards/AttentionCard.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useId } from 'vue';

import {
  HELD_MESSAGE_ASK,
  KIND_LABEL,
  mcpFormText,
  MULTI_SELECT_HINT,
  PERMISSION_ACTIONS,
} from '../home/needs';
import { answerInTheSessionText, type PendingAsk } from './pending';

const props = withDefaults(
  defineProps<{
    ask: PendingAsk;
    /** Who asks, as the card's heading: "Claude is asking". */
    asker: string;
    /** The app the session runs in, where it is answered until Nakama can; null if not known. */
    launcher: string | null;
    /**
     * Whether its buttons answer (RPL-2b, RPL-5). Until then they are shown, aria-disabled, and
     * say where to answer instead.
     */
    answerable?: boolean;
  }>(),
  { answerable: false },
);

const emit = defineEmits<{
  /** Allow once (`true`) or Deny (`false`) was picked on a permission. */
  decide: [allow: boolean];
  /**
   * Options were picked on a question: their labels. One for now; a question that takes several
   * (`multiSelect`) sends every label picked once picking them comes (RPL-5).
   */
  pick: [labels: string[]];
}>();

/** The explanation under disabled buttons, which each of them points to. */
const noteId = useId();
const hasActions = computed(
  () =>
    props.ask.kind === 'permission' ||
    (props.ask.kind === 'question' && props.ask.options.length > 0),
);

/** A button's description: its option's tooltip, if any, then why it cannot be used yet. */
function describedBy(tooltip: string | undefined): string | undefined {
  if (props.answerable) return tooltip;
  return tooltip ? `${tooltip} ${noteId}` : noteId;
}

function decide(index: number): void {
  if (props.answerable) emit('decide', index === 0);
}

function pick(label: string): void {
  if (props.answerable) emit('pick', [label]);
}
</script>

<template>
  <!-- PRD 08 FR-5: what the session waits on, after its conversation, as Home's card for the wait
       says it. Answering comes with RPL-2b and RPL-5 (`answerable`, `decide`, `pick`): until then
       the buttons are aria-disabled (focusable, so their explanation is read) and do nothing. A
       held message is approved in the session: it has no buttons. -->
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
      <template v-if="ask.kind === 'permission'">
        <button
          v-for="(label, index) in PERMISSION_ACTIONS"
          :key="label"
          type="button"
          class="btn"
          :class="{ 'btn-primary': index === 0 }"
          :aria-disabled="answerable ? undefined : 'true'"
          :aria-describedby="describedBy(undefined)"
          data-test="pending-ask-action"
          @click="decide(index)"
        >
          {{ label }}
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
            :aria-disabled="answerable ? undefined : 'true'"
            :aria-describedby="describedBy(tip.attrs['aria-describedby'])"
            data-test="pending-ask-action"
            @click="pick(option.label)"
          >
            {{ option.label }}
          </button>
        </Tooltip>
      </template>
    </template>

    <!-- Until it can be answered here, where to answer: a held message says so itself. -->
    <template v-if="!answerable && ask.kind !== 'held_message'" #footer>
      <p :id="noteId" class="pending-ask-note" data-test="pending-ask-note">
        {{ answerInTheSessionText(launcher) }}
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

.pending-ask-note {
  padding-block: 4px;
}
</style>
