<script setup lang="ts">
import Tooltip from '../tooltip/Tooltip.vue';

defineOptions({ inheritAttrs: false });

defineProps<{
  /** The code, such as a command, shown on one line. */
  code: string;
}>();
</script>

<template>
  <!-- One line of code, such as the command a permission asks to run: cut off at the end when it
       does not fit, with the whole of it in a tooltip. Screen readers read it whole. Other
       attributes go to the code element. -->
  <Tooltip v-slot="tip" :text="code" mode="redundant" only-when-truncated>
    <code :ref="tip.trigger" class="code-line" data-test="code-line" v-bind="$attrs">{{
      code
    }}</code>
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
  font-size: var(--text-xs);
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
