<script setup lang="ts">
import DetailList from '@nakama/ui/details/DetailList.vue';
import DetailSection from '@nakama/ui/details/DetailSection.vue';
import StatTile from '@nakama/ui/details/StatTile.vue';
import { planHeading, planProgress } from '@nakama/ui/plan/plan';
import PlanSteps from '@nakama/ui/plan/PlanSteps.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import { useNow } from '@nakama/ui/time/useNow';
import { computed, toRef, useId } from 'vue';

import type { SessionSummary } from '../../bindings';
import { useHomeDir } from '../home/useProjects';
import {
  type ConversationPlan,
  NO_PLAN,
  NO_TRANSCRIPT,
  railItems,
  railPlan,
  REVEAL_LABEL,
  shownPlan,
  USAGE,
} from './details';
import type { AgentRow } from './list';
import { useReveal } from './useReveal';

const props = defineProps<{
  /** The open session. */
  session: SessionSummary;
  /** Its row: the status as shown, and since when. */
  row: AgentRow;
  /**
   * The plan as its transcript leaves it, when the conversation is read: shown instead of the
   * plan the hooks reported when it is newer ([`shownPlan`]).
   */
  plan?: ConversationPlan | null;
}>();

const home = useHomeDir();
const now = useNow();
const items = computed(() =>
  railItems(props.session, props.row.statusLabel, home.value, now.value),
);
const plan = computed(() =>
  railPlan(shownPlan(props.session.plan, props.session.plan_at, props.plan ?? null)),
);
const heading = computed(() => (plan.value ? planHeading(planProgress(plan.value)) : 'Plan'));
const hasTranscript = computed(() => (props.session.transcript_path?.trim() ?? '') !== '');
const { error, reveal } = useReveal(toRef(props, 'session'));
const noteId = useId();

function onReveal(): void {
  if (hasTranscript.value) void reveal();
}
</script>

<template>
  <!-- PRD 08 FR-10: the session's facts, the agent's plan with its progress, the usage slot
       (USG-6 fills it), and Reveal transcript in Finder, as on the Agents board's rail. -->
  <aside class="details-rail" aria-label="Session details" data-test="details-rail">
    <DetailSection heading="Session">
      <DetailList :items>
        <template #value="{ item }">
          <template v-if="item.id === 'state'"
            >{{ item.value }}<span aria-hidden="true"> · </span
            ><span class="visually-hidden">, for </span
            ><RelativeTime :since-us="row.sinceUs" data-test="rail-state-time"
          /></template>
          <template v-else>{{ item.value }}</template>
        </template>
      </DetailList>
    </DetailSection>

    <DetailSection :heading data-test="rail-plan">
      <PlanSteps v-if="plan" :steps="plan" />
      <p v-else class="details-rail-empty" data-test="rail-no-plan">
        <span class="details-rail-empty-title">{{ NO_PLAN.title }}</span>
        {{ NO_PLAN.hint }}
      </p>
    </DetailSection>

    <!-- A designed empty slot until token and cost tracking (USG-6) fills it. -->
    <DetailSection :heading="USAGE.heading" data-test="rail-usage">
      <div class="details-rail-usage">
        <StatTile :label="USAGE.tokens" />
        <StatTile :label="USAGE.cost" />
      </div>
      <p class="details-rail-note">{{ USAGE.note }}</p>
    </DetailSection>

    <div class="details-rail-reveal">
      <!-- aria-disabled, not disabled, without a transcript: focusable, so its reason is read. -->
      <button
        type="button"
        class="btn details-rail-button"
        :aria-disabled="hasTranscript ? undefined : 'true'"
        :aria-describedby="hasTranscript ? undefined : noteId"
        data-test="reveal-transcript"
        @click="onReveal"
      >
        {{ REVEAL_LABEL }}
      </button>
      <p v-if="!hasTranscript" :id="noteId" class="details-rail-note" data-test="reveal-note">
        {{ NO_TRANSCRIPT }}
      </p>
      <p v-if="error" class="details-rail-error" role="alert" data-test="reveal-error">
        {{ error }}
      </p>
    </div>
  </aside>
</template>

<style scoped>
.details-rail {
  display: flex;
  flex-direction: column;
  gap: 22px;
  min-width: 0;
  padding: 20px;
}

/* The rail scrolls: its sections keep their size rather than squeeze into a short window. */
.details-rail > * {
  flex-shrink: 0;
}

.details-rail-empty,
.details-rail-note,
.details-rail-error {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.details-rail-error {
  color: var(--color-muted);
}

.details-rail-empty-title {
  display: block;
  color: var(--color-muted);
  font-size: var(--text-sm);
}

.details-rail-usage {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.details-rail-reveal {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
}

/* Quiet, as on the board: an outlined button in the muted colour. */
.details-rail-button {
  background: transparent;
  color: var(--color-muted);
  font: inherit;
  font-size: var(--text-sm);
}

.details-rail-button:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
}

.details-rail-button[aria-disabled='true'] {
  cursor: default;
  border-style: dashed;
}

.details-rail-button[aria-disabled='true']:hover {
  background: transparent;
  color: var(--color-muted);
}
</style>
