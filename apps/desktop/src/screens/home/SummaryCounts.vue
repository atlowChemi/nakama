<script setup lang="ts">
import RelativeTime from '../../components/time/RelativeTime.vue';
import CountCard from './CountCard.vue';
import { endedTodayText, type HomeSummary } from './summary';

defineProps<{ summary: HomeSummary }>();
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
      <!-- Each activity stays on one line; the dot stays with the one before it when they wrap. -->
      <CountCard
        status="working"
        label="Working"
        :count="summary.working.count"
        data-test="count-working"
      >
        <template v-for="(activity, index) in summary.working.activities" :key="activity"
          >{{ index > 0 ? ' ' : ''
          }}<span class="nowrap"
            >{{ activity }}{{ index < summary.working.activities.length - 1 ? ' ·' : '' }}</span
          ></template
        >
      </CountCard>
      <CountCard status="idle" label="Idle" :count="summary.idle.count" data-test="count-idle">
        {{ endedTodayText(summary.idle.endedToday) }}
      </CountCard>
    </ul>
  </section>
</template>

<style scoped>
.nowrap {
  white-space: nowrap;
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
