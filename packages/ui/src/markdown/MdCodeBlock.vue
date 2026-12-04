<script setup lang="ts">
import { computed, ref, useTemplateRef } from 'vue';

import { useOverflow } from '../blocks/useOverflow';
import { CodeLines } from './CodeLines';
import { useHighlight } from './useHighlight';

const props = defineProps<{
  /** The code, as text. */
  code: string;
  /** The fence's language, as written; shown as the block's label. */
  lang: string | null;
  /** The fence is closed or its message complete: only then is it highlighted, once. */
  complete: boolean;
}>();

const lines = useHighlight(
  () => props.code,
  () => props.lang,
  () => props.complete,
);
const block = useTemplateRef<HTMLElement>('block');
const scrolls = useOverflow(block);

/** Lines rendered as spans above and below what shows; moves in steps of this many lines. */
const MARGIN_LINES = 40;
/** The most lines the box shows (its max-height below). */
const SHOWN_LINES = 24;

/** The first line in view, rounded down to a step, so scrolling re-renders rarely. */
const firstShown = ref(0);
function onScroll(): void {
  const pre = block.value;
  if (!pre) return;
  const lineHeight = Number.parseFloat(getComputedStyle(pre).lineHeight) || 18;
  const line = Math.floor(pre.scrollTop / lineHeight);
  firstShown.value = line - (line % MARGIN_LINES);
}
const from = computed(() => Math.max(0, firstShown.value - MARGIN_LINES));
const to = computed(() => firstShown.value + SHOWN_LINES + 2 * MARGIN_LINES);
</script>

<template>
  <!-- A code block from a message (ADR 0003). Plain monospace until it is complete and Shiki has
       highlighted it; then one span per token, coloured through CSSOM with the theme's CSS
       variables. Long lines scroll sideways; the block takes focus only when it scrolls. -->
  <figure class="md-code" :data-lang="lang ?? undefined">
    <figcaption v-if="lang" class="md-code-lang">{{ lang }}</figcaption>
    <pre
      ref="block"
      class="md-code-pre mono"
      :tabindex="scrolls ? 0 : undefined"
      :data-highlighted="lines ? 'true' : undefined"
      @scroll.passive="onScroll"
    ><CodeLines :code :lines :from :to /></pre>
  </figure>
</template>

<style scoped>
.md-code {
  min-width: 0;
  margin: 0;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--shiki-background, var(--color-code-bg));
}

.md-code-lang {
  padding: 4px 10px 0;
  color: var(--color-muted);
  font-size: var(--text-2xs);
  letter-spacing: var(--tracking-wide);
  text-transform: uppercase;
}

.md-code-pre {
  max-height: calc(24lh + 16px);
  margin: 0;
  padding: 8px 10px;
  overflow: auto;
  color: var(--shiki-foreground, var(--color-text));
  font-size: var(--text-code);
  line-height: var(--leading-code);
  tab-size: 4;
  white-space: pre;
}

.md-code-pre:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: -2px;
}
</style>
