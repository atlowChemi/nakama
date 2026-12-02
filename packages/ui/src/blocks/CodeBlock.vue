<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { useOverflow } from './useOverflow';

defineProps<{
  /** The code, shown as text exactly as given, wrapped to the block's width. */
  code: string;
}>();

const block = useTemplateRef<HTMLElement>('block');
const scrolls = useOverflow(block);
</script>

<template>
  <!-- Code such as a shell command, in full: it wraps, never scrolls sideways, and scrolls down
       past a few lines. Only then is it focusable, so the keyboard can scroll it too. Other
       attributes (data-test) go to the block itself. -->
  <pre ref="block" class="code-block mono" :tabindex="scrolls ? 0 : undefined"><code>{{
    code
  }}</code></pre>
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
  color: var(--color-text);
  font-size: var(--text-code);
  line-height: var(--leading-code);
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}
</style>
