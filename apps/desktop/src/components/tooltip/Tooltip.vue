<script setup lang="ts">
import {
  computed,
  type ComponentPublicInstance,
  shallowRef,
  useId,
  useTemplateRef,
  watch,
} from 'vue';

import { closestFocusable, isTruncated, tooltipHost } from './truncation';
import { type TooltipPlacement, useTooltip } from './useTooltip';

const props = withDefaults(
  defineProps<{
    /** What the tooltip says. */
    text: string;
    /**
     * How it relates to its trigger, so nothing is announced twice:
     * - `label`: the trigger shows no text (an icon), so the tooltip names it (aria-labelledby);
     * - `description`: it adds to the trigger's own name (aria-describedby);
     * - `redundant`: it shows text assistive technology already gets from the trigger (text cut
     *   off on screen, a visually hidden description), so it is hidden from it.
     */
    mode?: 'label' | 'description' | 'redundant';
    /** Opens only while the trigger cuts its text off (checked as it is about to open). */
    onlyWhenTruncated?: boolean;
    /** Never opens, and links nothing to the trigger. */
    disabled?: boolean;
    placement?: TooltipPlacement;
    /** Focus of the link or button around the trigger opens it too (text inside a row link). */
    onFocusWithin?: boolean;
  }>(),
  {
    mode: 'description',
    onlyWhenTruncated: false,
    disabled: false,
    placement: 'top',
    onFocusWithin: false,
  },
);

const id = useId();
const trigger = shallowRef<HTMLElement | null>(null);
const tip = useTemplateRef<HTMLElement>('tip');

useTooltip(trigger, tip, {
  enabled: () => !props.disabled,
  shouldOpen: () =>
    !props.onlyWhenTruncated || (trigger.value !== null && isTruncated(trigger.value)),
  placement: () => props.placement,
  focusTarget: (element) => (props.onFocusWithin ? closestFocusable(element) : element),
});

/** The trigger's landmark, once it is known: the tooltip lives there (see the template). */
const host = shallowRef<HTMLElement | null>(null);
watch(trigger, (element) => {
  host.value = element ? tooltipHost(element) : null;
});

/** Attributes for the trigger: what links it to the tooltip. */
const attrs = computed<{ 'aria-labelledby'?: string; 'aria-describedby'?: string }>(() => {
  if (props.disabled) return {};
  if (props.mode === 'label') return { 'aria-labelledby': id };
  if (props.mode === 'description') return { 'aria-describedby': id };
  return {};
});

/** A function ref for the trigger element. */
function setTrigger(element: Element | ComponentPublicInstance | null): void {
  trigger.value = element instanceof HTMLElement ? element : null;
}
</script>

<template>
  <slot :trigger="setTrigger" :attrs />
  <!--
    At the end of the trigger's landmark: inside it, so the page keeps all content in landmarks,
    but outside the trigger and any link around it, so it is never part of their name or a click
    on them. It opens as a popover in the top layer, so nothing there clips it.
  -->
  <Teleport v-if="host && !disabled" :to="host">
    <span
      :id
      ref="tip"
      role="tooltip"
      class="tooltip"
      :aria-hidden="mode === 'redundant' ? 'true' : undefined"
      data-test="tooltip"
      >{{ text }}</span
    >
  </Teleport>
</template>

<style scoped>
/* A manual popover in the top layer, placed in fixed coordinates by useTooltip. */
.tooltip {
  position: fixed;
  inset: auto;
  top: 0;
  left: 0;
  max-width: min(360px, calc(100vw - 16px));
  margin: 0;
  padding: 5px 8px;
  border: 1px solid var(--color-tooltip-border);
  border-radius: var(--radius-xs);
  background: var(--color-tooltip-bg);
  box-shadow: var(--shadow-overlay);
  color: var(--color-tooltip-text);
  font-family: var(--font-sans);
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  line-height: 1.35;
  overflow-wrap: anywhere;
  white-space: normal;
  pointer-events: auto;
}

/* Closed: not shown, also where the Popover API's own styles are missing. */
.tooltip:not([data-open]) {
  display: none;
}

@media (prefers-reduced-motion: no-preference) {
  .tooltip {
    transition: opacity var(--duration-fast) var(--ease-standard);
  }

  @starting-style {
    .tooltip[data-open] {
      opacity: 0;
    }
  }
}
</style>
