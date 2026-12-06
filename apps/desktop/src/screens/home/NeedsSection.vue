<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import { useTemplateRef } from 'vue';

import { NOTHING_NEEDS_YOU } from './needs';
import NeedsCard from './NeedsCard.vue';
import { useNeeds } from './useNeeds';

const { items, hold, replyOf, decide, answerOf, answer, answerInWords } = useNeeds(
  useTemplateRef<HTMLElement>('section'),
  useTemplateRef<HTMLElement>('heading'),
);
</script>

<template>
  <!-- PRD 07 FR-3: every wait, oldest first; FR-7: says so when nothing waits. While the pointer
       or focus is here, answered cards stay in place (FR-8). The heading takes focus when the
       last focused card leaves. -->
  <section
    ref="section"
    class="needs"
    aria-labelledby="needs-heading"
    data-test="needs"
    @pointerenter="hold.onPointer"
    @pointermove="hold.onPointer"
    @pointerleave="hold.onPointer"
    @focusin="hold.onFocus"
    @focusout="hold.onFocus"
  >
    <h2 id="needs-heading" ref="heading" tabindex="-1" class="needs-heading">Needs you</h2>
    <ul v-if="items.length > 0" class="needs-list" data-test="needs-list">
      <li v-for="item in items" :key="item.need.id">
        <NeedsCard
          :need="item.need"
          :answered="item.answered"
          :reply="item.need.kind === 'permission' ? replyOf(item.need) : undefined"
          :answer="item.need.kind === 'question' ? answerOf(item.need) : undefined"
          @decide="(choice) => decide(item.need, choice)"
          @answer="(option) => answer(item.need, option)"
          @answer-in-words="(text) => answerInWords(item.need, text)"
        />
      </li>
    </ul>
    <EmptyState
      v-else
      :title="NOTHING_NEEDS_YOU.title"
      :hint="NOTHING_NEEDS_YOU.hint"
      data-test="needs-empty"
    />
  </section>
</template>

<style scoped>
.needs {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* Oldest first, in reading order; cards wrap down to one column, and min() keeps a card from
   forcing a sideways scroll in a narrow window (PRD 07 AC-6). */
.needs-heading:focus {
  outline: none;
}

.needs-heading:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

.needs-list {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(320px, 100%), 1fr));
  gap: 12px;
  margin: 0;
  padding: 0;
  list-style: none;
}
</style>
