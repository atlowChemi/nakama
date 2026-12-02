<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';

import { NOTHING_NEEDS_YOU } from './needs';
import NeedsCard from './NeedsCard.vue';
import { useNeeds } from './useNeeds';

const needs = useNeeds();
</script>

<template>
  <!-- PRD 07 FR-3: every wait, oldest first; FR-7: says so when nothing waits. -->
  <section class="needs" aria-labelledby="needs-heading" data-test="needs">
    <h2 id="needs-heading">Needs you</h2>
    <ul v-if="needs.length > 0" class="needs-list" data-test="needs-list">
      <li v-for="need in needs" :key="need.id"><NeedsCard :need /></li>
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
.needs-list {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(320px, 100%), 1fr));
  gap: 12px;
  margin: 0;
  padding: 0;
  list-style: none;
}
</style>
