<script setup lang="ts">
import { useId } from 'vue';

defineProps<{
  /** The section's heading, shown as a small overline: "Session", "Plan · step 2 of 4". */
  heading: string;
}>();

const id = useId();
</script>

<template>
  <!-- One part of a details rail, as on the Agents board: an uppercase overline over its content.
       Labelled by its heading, so it is a named region. -->
  <section class="detail-section" :aria-labelledby="id" data-test="detail-section">
    <h2 :id class="detail-section-heading" data-test="detail-section-heading">{{ heading }}</h2>
    <slot />
  </section>
</template>

<style scoped>
.detail-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.detail-section-heading {
  color: var(--color-subtle);
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  letter-spacing: 0.06em;
  text-transform: uppercase;
}
</style>
