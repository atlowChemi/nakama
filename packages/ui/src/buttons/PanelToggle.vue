<script setup lang="ts">
import type { IconName } from '../sidebar/icons';
import ShellIcon from '../sidebar/ShellIcon.vue';
import Tooltip from '../tooltip/Tooltip.vue';

defineOptions({ inheritAttrs: false });

withDefaults(
  defineProps<{
    /**
     * What the button does, which names it and is its tooltip: "Hide details" or "Show details". It
     * changes with the state, so no `aria-pressed` or `aria-expanded` (that would say it twice).
     */
    label: string;
    /** The panel's side, as drawn: `sidebar` for one at the start, `details` at the end. */
    icon: IconName;
    /** Whether the panel shows: the icon is drawn in the full text colour. */
    shown: boolean;
    /** The panel's id while it is in the document, for `aria-controls`. */
    controls?: string | null;
    /** Its keyboard shortcut in ARIA's form (`Control+Meta+S`), for `aria-keyshortcuts`. */
    keyshortcuts?: string | null;
  }>(),
  { controls: null, keyshortcuts: null },
);

const emit = defineEmits<{ toggle: [] }>();
</script>

<template>
  <!-- A toolbar button that shows or hides a panel of the screen (CNV-7). Other attributes
       (data-test) go to the button. -->
  <Tooltip v-slot="tip" :text="label" mode="label">
    <button
      :ref="tip.trigger"
      v-bind="{ ...tip.attrs, ...$attrs }"
      type="button"
      class="panel-toggle"
      :class="{ 'panel-toggle--shown': shown }"
      :aria-controls="controls ?? undefined"
      :aria-keyshortcuts="keyshortcuts ?? undefined"
      @click="emit('toggle')"
    >
      <ShellIcon :name="icon" />
    </button>
  </Tooltip>
</template>

<style scoped>
/* An icon button drawn 36 px square, as the design's buttons are, with a 44 px hit area (Q31)
   from a transparent ::before 4 px past each edge. */
.panel-toggle {
  position: relative;
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 36px;
  height: 36px;
  padding: 0;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-muted);
  cursor: pointer;
}

.panel-toggle::before {
  content: '';
  position: absolute;
  inset: -4px;
}

.panel-toggle:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
}

.panel-toggle:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 0;
}

.panel-toggle--shown {
  color: var(--color-text);
}
</style>
