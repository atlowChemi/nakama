<script setup lang="ts">
import { durationText } from '@nakama/ui/conversation/conversation';
import ConversationDivider from '@nakama/ui/conversation/ConversationDivider.vue';
import Disclosure from '@nakama/ui/conversation/Disclosure.vue';
import ImageTiles from '@nakama/ui/conversation/ImageTiles.vue';
import MessageCard from '@nakama/ui/conversation/MessageCard.vue';
import QuestionCard from '@nakama/ui/conversation/QuestionCard.vue';
import ToolCallRow from '@nakama/ui/conversation/ToolCallRow.vue';
import { commandLanguage } from '@nakama/ui/markdown/highlight';
import Markdown from '@nakama/ui/markdown/Markdown.vue';
import { planHeading, planProgress } from '@nakama/ui/plan/plan';
import PlanSteps from '@nakama/ui/plan/PlanSteps.vue';
import { computed } from 'vue';

import type { Item } from '../../bindings';
import {
  compactionText,
  decisionText,
  itemTime,
  peerByline,
  promptByline,
  questionView,
  slashText,
  taskLabel,
  taskStatus,
  toolDetail,
  toolInput,
} from './conversation';
import { railPlan } from './details';
import { ASKED_BELOW } from './pending';
import { useImageTiles, useOpenImage } from './useConversationImages';

const props = defineProps<{
  /** The item: agent and user output, shown as text or sanitized markdown only. */
  item: Item;
  /** Whether its body shows, for the kinds that fold. */
  expanded: boolean;
  /**
   * For a pending question: the card after the conversation asks it (CNV-5), so this one only
   * points there.
   */
  askedBelow?: boolean;
}>();

const emit = defineEmits<{
  'update:expanded': [expanded: boolean];
  /** A link in a message was clicked: open it outside the app. */
  'open-link': [href: string];
}>();

const when = computed(() => itemTime(props.item.at_ms));

/** The plan an update leaves, its steps and heading. */
const plan = computed(() => {
  if (props.item.kind !== 'plan_update') return null;
  const steps = railPlan(props.item.plan) ?? [];
  return { steps, heading: planHeading(planProgress(steps)) };
});

/** A prompt's images, and an expanded tool call's (CNV-8): each read once it shows. */
const images = useImageTiles(() => {
  const { item } = props;
  if (item.kind === 'prompt') return item.images ?? [];
  if (item.kind === 'tool_call' && props.expanded) return item.images ?? [];
  return [];
});

const openImage = useOpenImage();

/** A tool call's input as JSON, made only once its row is expanded. */
const input = computed(() =>
  props.item.kind === 'tool_call' && props.expanded ? toolInput(props.item) : null,
);

/** Image `index` asked for the larger view, from its thumbnail `opener`. */
function open(index: number, opener: HTMLElement): void {
  const tile = images.value[index];
  if (tile && openImage) openImage(tile, opener);
}

const question = computed(() => (props.item.kind === 'question' ? questionView(props.item) : null));

function toggle(expanded: boolean): void {
  emit('update:expanded', expanded);
}

function openLink(href: string): void {
  emit('open-link', href);
}
</script>

<template>
  <!-- One conversation item (PRD 08 FR-5), drawn from @nakama/ui's conversation pieces. Long
       bodies (thinking, tool output, task results, summaries) fold; the parent keeps which are
       open, so an item re-rendered by an update stays as it was. -->
  <div class="conversation-item" :data-kind="item.kind" data-test="conversation-item">
    <MessageCard
      v-if="item.kind === 'prompt'"
      v-bind="promptByline(item)"
      :time="when.time"
      :datetime="when.datetime"
    >
      <p v-if="item.text" class="conversation-text">{{ item.text }}</p>
      <ImageTiles v-if="images.length > 0" :images data-test="prompt-images" @open="open" />
    </MessageCard>

    <MessageCard
      v-else-if="item.kind === 'peer_message'"
      v-bind="peerByline(item.sender)"
      :time="when.time"
      :datetime="when.datetime"
    >
      <p class="conversation-text">{{ item.text }}</p>
    </MessageCard>

    <Markdown v-else-if="item.kind === 'text'" :source="item.text" @open-link="openLink" />

    <Disclosure
      v-else-if="item.kind === 'thinking'"
      variant="quiet"
      :expanded
      @update:expanded="toggle"
    >
      <template #summary>Thinking</template>
      <p class="conversation-text">{{ item.text }}</p>
    </Disclosure>

    <template v-else-if="item.kind === 'tool_call'">
      <ToolCallRow
        :name="item.name"
        :detail="toolDetail(item)"
        :lang="commandLanguage(item.name)"
        :input
        :input-truncated="item.input_truncated ?? false"
        :state="item.status"
        :duration="
          item.duration_ms === null || item.duration_ms === undefined
            ? null
            : durationText(item.duration_ms)
        "
        :decision="decisionText(item.decision)"
        :decision-denies="item.decision?.allowed === false"
        :output="item.output ?? null"
        :truncated="item.output_truncated ?? false"
        :expanded
        @update:expanded="toggle"
      />
      <ImageTiles
        v-if="expanded && images.length > 0"
        class="conversation-tool-images"
        :images
        data-test="tool-images"
        @open="open"
      />
    </template>

    <Disclosure v-else-if="item.kind === 'task_result'" :expanded @update:expanded="toggle">
      <template #summary>
        <span class="conversation-task-label">{{ taskLabel(item) }}</span>
        <span v-if="taskStatus(item)" class="conversation-task-status">{{ taskStatus(item) }}</span>
      </template>
      <p v-if="item.summary" class="conversation-text">{{ item.summary }}</p>
      <Markdown v-if="item.result" :source="item.result" @open-link="openLink" />
      <p v-else-if="!item.summary" class="conversation-note">No result.</p>
    </Disclosure>

    <p
      v-else-if="item.kind === 'question' && askedBelow"
      class="conversation-note"
      data-test="question-asked-below"
    >
      {{ ASKED_BELOW }}
    </p>
    <QuestionCard
      v-else-if="item.kind === 'question' && question"
      title="Claude asked"
      :questions="question.questions"
      :state="question.state"
    />

    <Disclosure
      v-else-if="item.kind === 'plan_update' && plan"
      variant="quiet"
      :expanded
      @update:expanded="toggle"
    >
      <template #summary>{{ plan.heading }}</template>
      <PlanSteps :steps="plan.steps" />
    </Disclosure>

    <MessageCard v-else-if="item.kind === 'recap'" author="Recap">
      <Markdown :source="item.recap" @open-link="openLink" />
      <p v-if="item.ask" class="conversation-ask">{{ item.ask }}</p>
    </MessageCard>

    <ConversationDivider v-else-if="item.kind === 'interrupt'" label="Interrupted" />

    <ConversationDivider
      v-else-if="item.kind === 'compaction'"
      :label="compactionText(item.pre_tokens, item.post_tokens)"
    >
      <Disclosure v-if="item.summary" variant="quiet" :expanded @update:expanded="toggle">
        <template #summary>Summary</template>
        <p class="conversation-text">{{ item.summary }}</p>
      </Disclosure>
    </ConversationDivider>

    <Disclosure v-else-if="item.kind === 'slash_command'" :expanded @update:expanded="toggle">
      <template #summary>
        <span class="conversation-command mono">{{ slashText(item.name, item.args) }}</span>
      </template>
      <pre
        v-if="item.output"
        class="conversation-output mono"
        tabindex="0"
      ><code>{{ item.output }}</code></pre>
      <p v-else class="conversation-note">No output.</p>
    </Disclosure>

    <Disclosure v-else-if="item.kind === 'shell_command'" :expanded @update:expanded="toggle">
      <template #summary>
        <span class="conversation-command mono">! {{ item.command ?? '' }}</span>
      </template>
      <pre
        v-if="item.output"
        class="conversation-output mono"
        tabindex="0"
      ><code>{{ item.output }}</code></pre>
      <pre
        v-if="item.error"
        class="conversation-output conversation-output--error mono"
        tabindex="0"
      ><code>{{ item.error }}</code></pre>
      <p v-if="!item.output && !item.error" class="conversation-note">No output.</p>
    </Disclosure>

    <p v-else-if="item.kind === 'notice'" class="conversation-notice">{{ item.text }}</p>
  </div>
</template>

<style scoped>
.conversation-item {
  /* Items space themselves with padding: the feed measures each item's box. */
  padding-block: 6px;
}

.conversation-tool-images {
  padding-inline-start: 12px;
}

.conversation-text {
  margin: 0;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.conversation-note,
.conversation-notice {
  margin: 4px 0 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.conversation-notice {
  margin: 0;
  text-align: center;
}

.conversation-ask {
  margin: 8px 0 0;
  font-weight: var(--weight-semibold);
}

.conversation-task-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conversation-task-status {
  flex: none;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.conversation-command {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  font-size: var(--text-code);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conversation-output {
  max-height: calc(20lh + 16px);
  margin: 0;
  padding: 8px 10px;
  overflow: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xs);
  background: var(--color-code-bg);
  font-size: var(--text-code);
  line-height: var(--leading-code);
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.conversation-output + .conversation-output {
  margin-block-start: 8px;
}

.conversation-output--error {
  color: var(--color-amber);
}

.conversation-output:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 1px;
}
</style>
