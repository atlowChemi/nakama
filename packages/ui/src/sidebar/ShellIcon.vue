<script setup lang="ts">
import { ICON_PATHS, type IconName } from './icons';

defineProps<{ name: IconName }>();
</script>

<template>
  <svg
    class="shell-icon"
    viewBox="0 0 24 24"
    width="18"
    height="18"
    aria-hidden="true"
    focusable="false"
  >
    <path v-for="(d, index) in ICON_PATHS[name]" :key="index" :d />
  </svg>
</template>

<style scoped>
.shell-icon {
  flex: none;
  fill: none;
  stroke: currentcolor;
  stroke-width: 1.75;
  stroke-linecap: round;
  stroke-linejoin: round;
}
</style>
