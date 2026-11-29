<script setup lang="ts">
import { useRelativeTime } from './useRelativeTime';

const props = withDefaults(
  defineProps<{
    /** The instant to count from, in epoch microseconds (`timestamp_us`). */
    sinceUs: number;
    /** Adds "ago", as in "updated 2m ago". */
    ago?: boolean;
  }>(),
  { ago: false },
);

const { short, long, iso } = useRelativeTime(
  () => props.sinceUs,
  () => props.ago,
);
</script>

<template>
  <time class="relative-time" :datetime="iso"
    ><span aria-hidden="true">{{ short }}</span
    ><span class="visually-hidden">{{ long }}</span></time
  >
</template>

<style scoped>
.relative-time {
  position: relative;
  font-family: var(--font-mono);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
</style>
