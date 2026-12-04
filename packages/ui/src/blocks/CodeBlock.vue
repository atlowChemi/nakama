<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { CodeTokens } from '../markdown/CodeLines';
import { useHighlight } from '../markdown/useHighlight';
import { useOverflow } from './useOverflow';

const props = withDefaults(
  defineProps<{
    /** The code, shown as text exactly as given, wrapped to the block's width. */
    code: string;
    /** Its language (`bash`), to highlight it once Shiki has loaded; null shows it plain. */
    lang?: string | null;
  }>(),
  { lang: null },
);

// Plain at first; coloured in a later task, so a page of cards never waits on the highlighter.
const lines = useHighlight(
  () => props.code,
  () => props.lang,
  () => true,
);
const block = useTemplateRef<HTMLElement>('block');
const scrolls = useOverflow(block);
</script>

<template>
  <!-- Code such as a shell command, in full: it wraps, never scrolls sideways, and scrolls down
       past a few lines. Only then is it focusable, so the keyboard can scroll it too. With a
       language, its tokens are coloured with the code tokens (4.5:1 on the code background); the
       text is the same either way. Other attributes (data-test) go to the block itself. -->
  <pre
    ref="block"
    class="code-block mono"
    :tabindex="scrolls ? 0 : undefined"
    :data-highlighted="lines ? 'true' : undefined"
  ><code><CodeTokens :code :lines /></code></pre>
</template>

<style scoped>
.code-block {
  min-width: 0;
  max-height: calc(8lh + 16px);
  margin: 0;
  padding: 8px 10px;
  overflow-y: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-code-bg);
  color: var(--shiki-foreground, var(--color-text));
  font-size: var(--text-code);
  line-height: var(--leading-code);
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}
</style>
