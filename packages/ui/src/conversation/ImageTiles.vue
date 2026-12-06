<script setup lang="ts">
import { type ImageTile, tileText } from './images';

defineProps<{
  /** The message's images, in order. */
  images: readonly ImageTile[];
}>();

const emit = defineEmits<{
  /** Shown image `index` was picked, by its thumbnail `opener`: focus goes back there. */
  open: [index: number, opener: HTMLElement];
}>();

function open(index: number, event: MouseEvent): void {
  if (event.currentTarget instanceof HTMLElement) emit('open', index, event.currentTarget);
}
</script>

<template>
  <!-- A message's images (CNV-8): a fixed-size thumbnail each, so the feed's rows keep their
       height while images load. A click, Enter or Space on one asks for the larger view
       (`open`), which `ImageViewer` shows: one per screen, outside the feed's rows, so a row the
       feed drops leaves it open. Images come as data: URLs from the app, never from the network.
       A tile that shows no image says why. -->
  <div class="image-tiles" data-image-tiles>
    <ul class="image-tiles-list" aria-label="Images">
      <li v-for="(image, index) in images" :key="image.key" class="image-tiles-item">
        <button
          v-if="image.state === 'shown' && image.src"
          type="button"
          class="image-tile"
          aria-haspopup="dialog"
          :aria-label="`Open ${image.label}`"
          :data-image-index="index"
          data-test="image-tile"
          @click="open(index, $event)"
        >
          <img class="image-tile-image" :src="image.src" alt="" draggable="false" />
        </button>
        <p
          v-else
          class="image-tile image-tile--note"
          :class="`image-tile--${image.state}`"
          :aria-busy="image.state === 'loading' ? 'true' : undefined"
          data-test="image-tile-note"
        >
          <span class="image-tile-text">{{ tileText(image) }}</span>
        </p>
      </li>
    </ul>
  </div>
</template>

<style scoped>
.image-tiles-list {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin: 8px 0 0;
  padding: 0;
  list-style: none;
}

.image-tiles-item {
  display: contents;
}

/* 128 × 96 whatever the image, so a row is the same height before and after it loads. */
.image-tile {
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  width: 128px;
  height: 96px;
  margin: 0;
  padding: 4px;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-bg);
}

button.image-tile {
  cursor: zoom-in;
  transition: border-color var(--duration-fast) var(--ease-standard);
}

button.image-tile:hover {
  border-color: var(--color-muted);
}

.image-tile-image {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}

.image-tile--note {
  border-style: dashed;
  color: var(--color-muted);
  font-size: var(--text-xs);
  line-height: 1.35;
  text-align: center;
}

.image-tile-text {
  overflow-wrap: anywhere;
}
</style>
