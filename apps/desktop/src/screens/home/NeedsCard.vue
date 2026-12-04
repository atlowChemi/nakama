<script setup lang="ts">
import CodeBlock from '@nakama/ui/blocks/CodeBlock.vue';
import AttentionCard from '@nakama/ui/cards/AttentionCard.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed, useId } from 'vue';

import {
  ANSWERED,
  ANSWERED_LABEL,
  answerElsewhereText,
  HELD_MESSAGE_ASK,
  KIND_LABEL,
  mcpFormText,
  MULTI_SELECT_HINT,
  type Need,
  OPEN_CONVERSATION,
  PERMISSION_ACTIONS,
  SUB_AGENT,
} from './needs';

const props = withDefaults(
  defineProps<{
    need: Need;
    /** Answered while the hold kept the card in place (see useNeeds): it is dimmed and says so. */
    answered?: boolean;
  }>(),
  { answered: false },
);

/** The explanation under the buttons, which every button points to. */
const noteId = useId();
const note = computed(() => (props.answered ? ANSWERED : answerElsewhereText(props.need.launcher)));
const hasActions = computed(
  () =>
    props.need.kind === 'permission' ||
    (props.need.kind === 'question' && props.need.options.length > 0),
);
/** A held message is approved in the session only: no buttons, so nothing to explain. */
const hasNote = computed(() => props.answered || props.need.kind !== 'held_message');

/** A button's description: its option's tooltip, if any, then why it cannot be used yet. */
function describedBy(tooltip: string | undefined): string {
  return tooltip ? `${tooltip} ${noteId}` : noteId;
}
</script>

<template>
  <!-- PRD 07 FR-3. Answering in place comes with PRD 09: until then the buttons are shown but
       aria-disabled (focusable, so their explanation is read) and do nothing. -->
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
      <CodeBlock v-if="need.summary" :code="need.summary" data-test="need-summary" />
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
      <template v-if="need.kind === 'permission'">
        <button
          v-for="(label, index) in PERMISSION_ACTIONS"
          :key="label"
          type="button"
          class="btn"
          :class="{ 'btn-primary': index === 0 }"
          aria-disabled="true"
          :aria-describedby="noteId"
          data-test="need-action"
        >
          {{ label }}
        </button>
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
            aria-disabled="true"
            :aria-describedby="describedBy(tip.attrs['aria-describedby'])"
            data-test="need-action"
          >
            {{ option.label }}
          </button>
        </Tooltip>
      </template>
    </template>

    <template #footer>
      <p v-if="hasNote" :id="noteId" class="need-note" data-test="need-note">{{ note }}</p>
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
