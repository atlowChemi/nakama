<script setup lang="ts">
import { onMounted, useTemplateRef, watch } from 'vue';

import type { ImageTile } from './images';

const props = defineProps<{
  /** The image shown larger; null while the view is closed. Only a shown tile opens it. */
  image: ImageTile | null;
}>();

const emit = defineEmits<{
  /** The view was closed, by its button, Escape or a click around the image. */
  close: [];
}>();

const dialog = useTemplateRef<HTMLDialogElement>('dialog');

/** Open the dialog while there is an image to show, and close it when there is none. */
function sync(): void {
  const element = dialog.value;
  if (!element) return;
  const shown = Boolean(props.image?.src);
  if (shown && !element.open) element.showModal();
  if (!shown && element.open) element.close();
}

onMounted(sync);
watch(() => props.image?.src ?? null, sync, { flush: 'post' });

function close(): void {
  dialog.value?.close();
}

/** The dialog closed: by the reader, unless the image was taken away first. */
function closed(): void {
  if (props.image) emit('close');
}

/** A click on the dim area around the image (the dialog itself) closes it. */
function clickedOutside(event: MouseEvent): void {
  if (event.target === dialog.value) close();
}
</script>

<template>
  <!-- An image shown larger (CNV-8), in a modal dialog: Escape, its Close button or a click
       around the image closes it, and the owner gives focus back to where it was opened from.
       Escape is handled here as well as by the browser, so any Escape key event closes it the
       same way. The image is a data: URL from the app, never from the network. -->
  <dialog
    ref="dialog"
    class="image-viewer"
    :aria-label="image?.label ?? 'Image'"
    data-test="image-viewer"
    @close="closed"
    @click="clickedOutside"
    @keydown.esc.prevent="close"
  >
    <figure v-if="image?.src" class="image-viewer-figure">
      <img class="image-viewer-image" :src="image.src" :alt="image.label" />
      <figcaption class="image-viewer-caption">{{ image.label }}</figcaption>
    </figure>
    <button type="button" class="image-viewer-close" data-test="image-viewer-close" @click="close">
      Close
    </button>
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
