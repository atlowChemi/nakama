<script setup lang="ts">
import { CodeTokens } from '../markdown/CodeLines';
import { useHighlight } from '../markdown/useHighlight';
import Tooltip from '../tooltip/Tooltip.vue';

defineOptions({ inheritAttrs: false });

const props = withDefaults(
  defineProps<{
    /** The code, such as a command, shown on one line. */
    code: string;
    /** Its language (`bash`), to highlight it once Shiki has loaded; null shows it plain. */
    lang?: string | null;
  }>(),
  { lang: null },
);

const lines = useHighlight(
  () => props.code,
  () => props.lang,
  () => true,
);
</script>

<template>
  <!-- One line of code, such as the command a permission asks to run: cut off at the end when it
       does not fit, with the whole of it in a tooltip. Screen readers read it whole. Other
       attributes go to the code element. With a language, its tokens are coloured; the tooltip
       keeps the plain text. -->
  <Tooltip v-slot="tip" :text="code" mode="redundant" only-when-truncated>
    <code
      :ref="tip.trigger"
      class="code-line"
      data-test="code-line"
      :data-highlighted="lines ? 'true' : undefined"
      v-bind="$attrs"
      ><CodeTokens :code :lines
    /></code>
  </Tooltip>
</template>

<style scoped>
.code-line {
  display: block;
  min-width: 0;
  padding: 6px 9px;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-code-bg);
  color: var(--shiki-foreground, var(--color-text));
  font-size: var(--text-xs);
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
