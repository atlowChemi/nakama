<script setup lang="ts">
import { computed, ref, useTemplateRef } from 'vue';

import { type ImageTile, tileText } from './images';

const props = defineProps<{
  /** The message's images, in order. */
  images: readonly ImageTile[];
}>();

const viewer = useTemplateRef<HTMLDialogElement>('viewer');
/** The thumbnails' buttons, by index, to give focus back to. */
const buttons: (HTMLButtonElement | null)[] = [];
/** The image the larger view shows, by index; null while it is closed. */
const opened = ref<number | null>(null);
const current = computed(() =>
  opened.value === null ? null : (props.images[opened.value] ?? null),
);

function setButton(index: number, element: unknown): void {
  buttons[index] = element instanceof HTMLButtonElement ? element : null;
}

function show(index: number): void {
  opened.value = index;
  viewer.value?.showModal();
}

function close(): void {
  viewer.value?.close();
}

/** The view closed, by its button, Escape or a click outside the image: focus goes back. */
function closed(): void {
  const index = opened.value;
  opened.value = null;
  if (index !== null) buttons[index]?.focus();
}

/** A click on the dim area around the image (the dialog itself) closes it. */
function clickedOutside(event: MouseEvent): void {
  if (event.target === viewer.value) close();
}
</script>

<template>
  <!-- A message's images (CNV-8): a fixed-size thumbnail each, so the feed's rows keep their
       height while images load; a click, Enter or Space opens a larger view, which Escape, its
       Close button or a click around the image closes. Images come as data: URLs from the app,
       never from the network. A tile that shows no image says why. Escape is handled here as
       well as by the browser, so any Escape key event closes the view the same way. -->
  <div class="image-tiles">
    <ul class="image-tiles-list" aria-label="Images">
      <li v-for="(image, index) in images" :key="image.key" class="image-tiles-item">
        <button
          v-if="image.state === 'shown' && image.src"
          :ref="(element) => setButton(index, element)"
          type="button"
          class="image-tile"
          aria-haspopup="dialog"
          :aria-label="`Open ${image.label}`"
          data-test="image-tile"
          @click="show(index)"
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
    <dialog
      ref="viewer"
      class="image-viewer"
      :aria-label="current?.label ?? 'Image'"
      data-test="image-viewer"
      @close="closed"
      @click="clickedOutside"
      @keydown.esc.prevent="close"
    >
      <figure v-if="current?.src" class="image-viewer-figure">
        <img class="image-viewer-image" :src="current.src" :alt="current.label" />
        <figcaption class="image-viewer-caption">{{ current.label }}</figcaption>
      </figure>
      <button
        type="button"
        class="image-viewer-close"
        data-test="image-viewer-close"
        @click="close"
      >
        Close
      </button>
    </dialog>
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

.image-viewer {
  max-width: min(92vw, 1200px);
  max-height: 92vh;
  padding: 12px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
  color: var(--color-text);
  box-shadow: var(--shadow-overlay);
}

.image-viewer::backdrop {
  background: rgb(0 0 0 / 0.6);
}

.image-viewer-figure {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  margin: 0;
}

.image-viewer-image {
  display: block;
  max-width: 100%;
  max-height: calc(92vh - 110px);
  object-fit: contain;
  background: var(--color-bg);
}

.image-viewer-caption {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.image-viewer-close {
  display: block;
  min-width: 44px;
  min-height: 44px;
  margin: 8px auto 0;
  padding: 0 16px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-btn-bg);
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-sm);
  cursor: pointer;
}
</style>
