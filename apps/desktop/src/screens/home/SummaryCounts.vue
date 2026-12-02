<script setup lang="ts">
import CountCard from '@nakama/ui/cards/CountCard.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import { computed } from 'vue';

import { activityText, type HomeSummary, idleSubline } from './summary';

const props = defineProps<{ summary: HomeSummary }>();

const idle = computed(() => idleSubline(props.summary.idle));
</script>

<template>
  <!-- PRD 07 FR-2. The usage card (current windows per provider) joins with PRD 10; until then it
       is absent, not an empty box (AC-4). -->
  <section class="counts" aria-labelledby="counts-heading" data-test="summary-counts">
    <h2 id="counts-heading" class="visually-hidden">Session counts</h2>
    <ul class="counts-list">
      <CountCard
        status="needs_you"
        label="Needs you"
        :count="summary.needsYou.count"
        :alert="summary.needsYou.count > 0"
        data-test="count-needs-you"
      >
        <template v-if="summary.needsYou.longestSinceUs !== null"
          >longest <RelativeTime :since-us="summary.needsYou.longestSinceUs"
        /></template>
        <template v-else>Nothing waiting</template>
      </CountCard>
      <CountCard
        status="working"
        label="Working"
        :count="summary.working.count"
        data-test="count-working"
      >
        {{ activityText(summary.working.activities) }}
      </CountCard>
      <!-- The figure counts Unread sessions too; the sub-line says how many (SHL-D2). -->
      <CountCard status="idle" label="Idle" :count="summary.idle.count" data-test="count-idle">
        <template v-if="idle.unread"
          ><span class="count-unread" data-test="count-unread">{{ idle.unread }}</span>&nbsp;·
          {{ idle.ended }}</template
        >
        <template v-else>{{ idle.ended }}</template>
      </CountCard>
    </ul>
  </section>
</template>

<style scoped>
/* Unread in the text colour, so it stands out from "ended today" without a status hue. */
.count-unread {
  color: var(--color-text);
  font-weight: var(--weight-semibold);
}

/*
 * Three across down to the narrowest window (800 px with the sidebar open), then wrapping; min()
 * keeps a card from forcing a sideways scroll.
 */
.counts-list {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(140px, 100%), 1fr));
  gap: 12px;
  margin: 0;
  padding: 0;
  list-style: none;
}
</style>
