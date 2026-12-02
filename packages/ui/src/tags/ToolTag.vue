<script setup lang="ts">
import { computed } from 'vue';

import Tooltip from '../tooltip/Tooltip.vue';
import { cutText } from './cut';

const props = withDefaults(
  defineProps<{
    /** The tool's name, such as `Cursor` or `Background job`; cut at 16 characters. */
    name: string;
    /** More about it, for its tooltip, such as which process reported an unknown tool. */
    description?: string | null;
  }>(),
  { description: null },
);

const shown = computed(() => cutText(props.name));
/** The full name, then the description: shown on hover when the tag is cut or has one. */
const full = computed(() =>
  [props.name, props.description].filter((part): part is string => Boolean(part)).join('. '),
);
const hasTooltip = computed(() => shown.value !== props.name || props.description !== null);
/** What screen readers hear: the full text as a sentence, apart from the text after it. */
const spoken = computed(() => `${full.value}${/[.!?]$/u.test(full.value) ? '' : '.'} `);
</script>

<template>
  <!-- The tool that reports a session when it is not Claude Code (PRD 03 FR-18a). A filled tag,
       so it never looks like the outlined worktree tag beside it. Screen readers get the full
       text from the hidden copy, so the tooltip is hidden from them. -->
  <Tooltip v-slot="tip" :text="full" mode="redundant" :disabled="!hasTooltip">
    <span :ref="tip.trigger" class="tool-tag" data-test="tool-tag"
      ><span class="visually-hidden">{{ spoken }}</span
      ><span aria-hidden="true" data-test="tool-tag-text">{{ shown }}</span></span
    >
  </Tooltip>
</template>

<style scoped>
/*
 * Filled with the second surface. Where that surface is the background too (a hovered row), the
 * container sets --tool-tag-bg to keep the tag filled.
 */
.tool-tag {
  display: inline-block;
  flex: none;
  padding: 0 5px;
  border-radius: var(--radius-xs);
  background: var(--tool-tag-bg, var(--color-surface-2));
  color: var(--color-text);
  font-family: var(--font-sans);
  font-size: var(--text-2xs);
  font-weight: var(--weight-semibold);
  line-height: 1.45;
  vertical-align: baseline;
  white-space: nowrap;
}
</style>
