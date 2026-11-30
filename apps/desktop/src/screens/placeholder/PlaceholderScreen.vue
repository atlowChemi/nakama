<script setup lang="ts">
import { computed } from 'vue';

import { PLACEHOLDERS, type PlannedScreen } from './placeholders';

const props = defineProps<{
  screen: PlannedScreen;
  /** The session a deep link opened (Agents only), until the conversation view exists. */
  session?: { source: string; id: string } | undefined;
}>();

const copy = computed(() => PLACEHOLDERS[props.screen]);
</script>

<template>
  <div class="placeholder" :data-test="`placeholder-${screen}`">
    <header>
      <h1>{{ copy.title }}</h1>
      <p class="placeholder-question">{{ copy.question }}</p>
    </header>
    <section class="placeholder-card" aria-labelledby="placeholder-coming">
      <h2 id="placeholder-coming">Coming in a later version</h2>
      <p>{{ copy.coming }}</p>
      <p v-if="session" class="placeholder-session" data-test="placeholder-session">
        This link opens session <code>{{ session.id }}</code> once the conversation view is built.
      </p>
    </section>
  </div>
</template>

<style scoped>
.placeholder {
  display: flex;
  flex-direction: column;
  gap: 24px;
  max-width: 720px;
  padding: 28px 32px 48px;
}

.placeholder-question {
  margin-top: 4px;
  color: var(--color-muted);
}

.placeholder-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 20px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.placeholder-session code {
  overflow-wrap: anywhere;
}

@media (max-width: 600px) {
  .placeholder {
    padding: 20px 16px 32px;
  }
}
</style>
