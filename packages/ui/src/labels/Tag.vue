<script setup lang="ts">
import { computed } from 'vue';

import Tooltip from '../tooltip/Tooltip.vue';
import { cutText } from './cut';

defineOptions({ inheritAttrs: false });

const props = withDefaults(
  defineProps<{
    /** The label, such as a tool's name. */
    text: string;
    /** More about it, in a tooltip and for assistive technology (the process behind "Unknown tool"). */
    description?: string | null;
    /** The most characters shown; a longer label is cut, with the whole of it in the tooltip. */
    max?: number;
  }>(),
  { description: null, max: 16 },
);

const shown = computed(() => cutText(props.text, props.max));
/** What the tooltip says: the whole label when it is cut, and the description. */
const tip = computed(() =>
  [shown.value === props.text ? null : props.text, props.description].filter(Boolean).join(' · '),
);
</script>

<template>
  <!-- A small filled label (SHL-D2's tool label): surface-2, 11 px semibold. A label longer than
       `max` characters is cut, and the tooltip holds all of it; screen readers read it whole. -->
  <Tooltip v-slot="trigger" :text="tip" mode="redundant" :disabled="tip === ''">
    <span :ref="trigger.trigger" class="tag" data-test="tag" v-bind="$attrs"
      ><span aria-hidden="true">{{ shown }}</span
      ><span class="visually-hidden"
        >{{ text }}<template v-if="description">, {{ description }}</template></span
      ></span
    >
  </Tooltip>
</template>

<style scoped>
.tag {
  flex: none;
  padding: 0 5px;
  border-radius: var(--radius-xs);
  background: var(--color-surface-2);
  color: var(--color-text);
  font-size: var(--text-2xs);
  font-weight: var(--weight-semibold);
  white-space: nowrap;
}
</style>
