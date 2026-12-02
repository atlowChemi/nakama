<script setup lang="ts">
import type { ThemeChoice } from '@nakama/ui/styles/theme';

import { APPEARANCE_OPTIONS, systemText, useAppearance } from './appearance';

const { choice, system, choose } = useAppearance();

function pick(value: ThemeChoice): void {
  choose(value);
}
</script>

<template>
  <fieldset class="appearance" aria-describedby="appearance-system">
    <!-- A radio group drawn as a segmented control: Tab reaches it, arrow keys move the choice. -->
    <legend class="appearance-legend">Appearance</legend>
    <div class="segments">
      <label v-for="option in APPEARANCE_OPTIONS" :key="option.value" class="segment">
        <input
          type="radio"
          name="appearance"
          class="segment-input"
          :value="option.value"
          :checked="choice === option.value"
          :data-test="`appearance-${option.value}`"
          @change="pick(option.value)"
        />
        <span class="segment-label">{{ option.label }}</span>
      </label>
    </div>
    <p id="appearance-system" class="appearance-system" data-test="appearance-follows">
      {{ systemText(system) }}
    </p>
  </fieldset>
</template>

<style scoped>
.appearance {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  border: 0;
  min-width: 0;
}

.appearance-legend {
  padding: 0;
  margin-bottom: 10px;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
}

.segments {
  display: inline-flex;
  align-self: flex-start;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  background: var(--color-btn-bg);
}

.segment {
  position: relative;
  display: inline-flex;
}

/* The input is the target (Q31): sized explicitly, since WebKit draws a native radio at its own
   12 px whatever its insets, it covers its segment and reaches 7 px above and below it, so the 36 px
   control has a 44 px hit area. Segments sit side by side, so targets never overlap. */
.segment-input {
  position: absolute;
  top: -7px;
  left: 0;
  width: 100%;
  height: calc(100% + 14px);
  margin: 0;
  appearance: none;
  opacity: 0;
  cursor: pointer;
}

/* With the group's padding and border, the control is drawn 36 px tall, as designed. */
.segment-label {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 76px;
  min-height: 30px;
  padding: 0 14px;
  border-radius: calc(var(--radius-sm) - 2px);
  color: var(--color-muted);
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  pointer-events: none;
}

.segment-input:checked + .segment-label {
  background: var(--color-surface);
  color: var(--color-text);
  box-shadow: 0 0 0 1px var(--color-border);
}

.segment-input:focus-visible + .segment-label {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

.appearance-system {
  color: var(--color-muted);
  font-size: var(--text-sm);
}
</style>
