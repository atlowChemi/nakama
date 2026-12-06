<script setup lang="ts">
import { computed, onMounted, shallowRef, useTemplateRef, watch } from 'vue';

import { imagePosition, type ImageTile, stepImage, viewable } from './images';

const props = defineProps<{
  /** The message's images, in order: the view moves among the ones that show. */
  images: readonly ImageTile[];
  /** Which of `images` is shown larger; null while the view is closed. Only a shown tile opens it. */
  index: number | null;
}>();

const emit = defineEmits<{
  /** The view was closed, by its button, Escape or a click around the image. */
  close: [];
  /** The reader moved to image `index` of the same message, by an arrow key or a button. */
  'update:index': [index: number];
}>();

const dialog = useTemplateRef<HTMLDialogElement>('dialog');

const image = computed(() => (props.index === null ? null : (props.images[props.index] ?? null)));
const previous = computed(() =>
  props.index === null ? null : stepImage(props.images, props.index, -1),
);
const next = computed(() =>
  props.index === null ? null : stepImage(props.images, props.index, 1),
);
/**
 * Where the image is among the message's images that show, when more than one does: "2 of 3".
 * Images still loading, or not shown, are neither counted nor stepped to.
 */
const position = computed(() => {
  const place = props.index === null ? null : imagePosition(props.images, props.index);
  return place && place.of > 1 ? `${place.at} of ${place.of}` : null;
});
/** What a screen reader is told after a step: the name of the image moved to. */
const announced = shallowRef('');

/** Open the dialog while there is an image to show, and close it when there is none. */
function sync(): void {
  const element = dialog.value;
  if (!element) return;
  const shown = viewable(image.value ?? undefined);
  if (shown && !element.open) {
    announced.value = '';
    element.showModal();
  }
  if (!shown && element.open) element.close();
}

onMounted(sync);
watch(() => image.value?.src ?? null, sync, { flush: 'post' });

function close(): void {
  dialog.value?.close();
}

/**
 * The dialog closed: by the reader, or as the image shown went from the message's images. Not
 * when the owner took the view away first (`index` null).
 */
function closed(): void {
  announced.value = '';
  if (props.index !== null) emit('close');
}

/** A click on the dim area around the image (the dialog itself) closes it. */
function clickedOutside(event: MouseEvent): void {
  if (event.target === dialog.value) close();
}

/** Move to the previous (`-1`) or next (`1`) image that shows; nothing at either end. */
function step(by: -1 | 1): void {
  const to = by < 0 ? previous.value : next.value;
  if (to === null) return;
  announced.value = props.images[to]?.label ?? '';
  emit('update:index', to);
}
</script>

<template>
  <!-- An image shown larger (CNV-8), in a modal dialog: Escape, its Close button or a click
       around the image closes it, and the owner gives focus back to the thumbnail of the image
       shown. It closes too when the image shown goes from the message's images. When more than
       one of them shows, the Left and Right arrow keys and the Previous and Next buttons move
       among those, stopping at either end, and a status line says which one is shown. Escape is
       handled here as well as by the browser, so any Escape key event closes it the same way. The
       image is a data: URL from the app, never from the network. -->
  <dialog
    ref="dialog"
    class="image-viewer"
    :aria-label="image?.label ?? 'Image'"
    data-test="image-viewer"
    @close="closed"
    @click="clickedOutside"
    @keydown.esc.prevent="close"
    @keydown.left.exact.prevent="step(-1)"
    @keydown.right.exact.prevent="step(1)"
  >
    <figure v-if="image?.src" class="image-viewer-figure">
      <img class="image-viewer-image" :src="image.src" :alt="image.label" />
      <figcaption class="image-viewer-caption">{{ image.label }}</figcaption>
    </figure>
    <div class="image-viewer-controls">
      <template v-if="position">
        <button
          type="button"
          class="image-viewer-button"
          aria-label="Previous image"
          :aria-disabled="previous === null ? 'true' : undefined"
          data-test="image-viewer-previous"
          @click="step(-1)"
        >
          <span aria-hidden="true">‹ </span>Previous
        </button>
        <span class="image-viewer-position" data-test="image-viewer-position">{{ position }}</span>
        <button
          type="button"
          class="image-viewer-button"
          aria-label="Next image"
          :aria-disabled="next === null ? 'true' : undefined"
          data-test="image-viewer-next"
          @click="step(1)"
        >
          Next<span aria-hidden="true"> ›</span>
        </button>
      </template>
      <button
        type="button"
        class="image-viewer-button"
        autofocus
        data-test="image-viewer-close"
        @click="close"
      >
        Close
      </button>
    </div>
    <p class="visually-hidden" role="status" aria-live="polite" data-test="image-viewer-status">
      {{ announced }}
    </p>
  </dialog>
</template>

<style scoped>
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

.image-viewer-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 8px;
  margin-top: 8px;
}

.image-viewer-position {
  min-width: 5em;
  color: var(--color-muted);
  font-size: var(--text-sm);
  font-variant-numeric: tabular-nums;
  text-align: center;
}

.image-viewer-button {
  min-width: 44px;
  min-height: 44px;
  padding: 0 16px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-btn-bg);
  color: var(--color-text);
  font: inherit;
  font-size: var(--text-sm);
}
</style>
