<script setup lang="ts">
import type { ShownQuestion, QuestionState } from './conversation';

defineProps<{
  /** Who asked, as the card's heading: "Claude asked", "An MCP server asked". */
  title: string;
  /** What was asked, each with its options and the answer it got. */
  questions: readonly ShownQuestion[];
  /** What became of the questions as a whole. */
  state: QuestionState;
}>();

const STATE_TEXT: Record<QuestionState, string> = {
  pending: 'Waiting for an answer',
  answered: 'Answered',
  skipped: 'Skipped',
  declined: 'Dismissed',
};
</script>

<template>
  <!-- Questions an agent or tool asked, read-only: each question, its options with the
       one picked marked, and what became of it. Answering from here comes later (RPL-5). Other
       attributes (data-test) go to the card. -->
  <article class="question-card" :class="`question-card--${state}`">
    <header class="question-card-head">
      <span class="question-card-title">{{ title }}</span>
      <span class="question-card-state">{{ STATE_TEXT[state] }}</span>
    </header>
    <section v-for="(asked, index) in questions" :key="index" class="question-card-question">
      <p v-if="asked.header" class="question-card-header">{{ asked.header }}</p>
      <p class="question-card-text">{{ asked.question }}</p>
      <ul
        class="question-card-options"
        :aria-label="asked.multiSelect ? 'Options, several may be picked' : 'Options'"
      >
        <li
          v-for="(option, at) in asked.options"
          :key="at"
          :class="{ 'question-card-picked': asked.picked.includes(option) }"
        >
          <span v-if="asked.picked.includes(option)" class="visually-hidden">Picked: </span
          >{{ option }}
        </li>
      </ul>
      <p v-if="asked.skipped" class="question-card-other">Skipped</p>
      <p v-else-if="asked.other" class="question-card-other">Answered: {{ asked.other }}</p>
    </section>
  </article>
</template>

<style scoped>
.question-card {
  min-width: 0;
  padding: 10px 14px 12px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
}

.question-card--pending {
  border-color: var(--color-amber-border);
  background: var(--color-amber-bg);
}

.question-card-head {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-block-end: 6px;
  font-size: var(--text-xs);
}

.question-card-title {
  font-weight: var(--weight-semibold);
}

.question-card-state {
  margin-inline-start: auto;
  color: var(--color-muted);
}

.question-card--pending .question-card-state {
  color: var(--color-amber);
}

.question-card-question + .question-card-question {
  margin-block-start: 10px;
}

.question-card-header {
  margin: 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.question-card-text {
  margin: 0 0 6px;
  font-size: var(--text-base);
}

.question-card-options {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.question-card-options li {
  padding: 2px 8px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-full);
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.question-card-options .question-card-picked {
  border-color: var(--color-text);
  color: var(--color-text);
  font-weight: var(--weight-semibold);
}

.question-card-other {
  margin: 6px 0 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
}
</style>
