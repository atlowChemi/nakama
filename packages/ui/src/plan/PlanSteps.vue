<script setup lang="ts">
import { type PlanStepView, STEP_STATE_LABEL } from './plan';

defineProps<{
  /** The steps, in order. */
  steps: readonly PlanStepView[];
}>();
</script>

<template>
  <!-- A plan's steps, as on the Agents board's rail: a filled mark for a step done, an amber ring
       for the one being worked on, a quiet ring for the rest. Each says its state in words too,
       for screen readers. Step texts are agent output, shown as text only. -->
  <ol class="plan-steps" data-test="plan-steps">
    <li
      v-for="(step, index) in steps"
      :key="index"
      class="plan-step"
      :class="`plan-step--${step.state}`"
      :data-state="step.state"
      data-test="plan-step"
    >
      <span class="plan-step-mark" aria-hidden="true" />
      <span class="plan-step-text"
        ><span class="visually-hidden">{{ STEP_STATE_LABEL[step.state] }}: </span
        >{{ step.text }}</span
      >
    </li>
  </ol>
</template>

<style scoped>
.plan-steps {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  font-size: var(--text-sm);
  list-style: none;
}

.plan-step {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

/* Centred on the text's first line. */
.plan-step-mark {
  flex: none;
  box-sizing: border-box;
  width: 14px;
  height: 14px;
  margin-top: 3px;
  border-radius: var(--radius-full);
}

.plan-step-text {
  min-width: 0;
  overflow-wrap: anywhere;
}

.plan-step--done {
  color: var(--color-muted);
}

.plan-step--done .plan-step-mark {
  background: var(--color-muted);
}

.plan-step--current {
  color: var(--color-text);
}

.plan-step--current .plan-step-mark {
  border: 2px solid var(--color-amber);
}

.plan-step--next {
  color: var(--color-subtle);
}

.plan-step--next .plan-step-mark {
  border: 1.5px solid var(--color-subtle);
}
</style>
