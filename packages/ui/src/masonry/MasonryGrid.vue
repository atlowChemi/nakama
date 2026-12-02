<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { MASONRY_STYLE, useMasonry } from './useMasonry';

/**
 * Cards in columns, each as tall as its content, packed under the one above (useMasonry). Columns
 * are at least `--masonry-column` wide (400 px by default) and wrap to one in a narrow window. Until
 * every card is measured it is an ordinary grid; then it gets `is-masonry`.
 */
const { ready } = useMasonry(useTemplateRef<HTMLElement>('grid'));
</script>

<template>
  <div ref="grid" class="masonry" :class="{ 'is-masonry': ready }" :style="MASONRY_STYLE">
    <slot />
  </div>
</template>

<style scoped>
/*
 * min() keeps a card from forcing a sideways scroll. Each card is only as tall as its content
 * (align-items: start), so useMasonry measures that.
 */
.masonry {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(var(--masonry-column, 400px), 100%), 1fr));
  align-items: start;
  gap: var(--masonry-gap);
}

/*
 * Masonry once every card is measured: small rows and no row gap, each card spanning its height
 * plus the gap (useMasonry), so the next card in a column starts right below it.
 */
.masonry.is-masonry {
  grid-auto-rows: var(--masonry-row);
  row-gap: 0;
  /* Each span includes the gap below its card; the last card in a column needs none. */
  margin-block-end: calc(-1 * var(--masonry-gap));
}
</style>
