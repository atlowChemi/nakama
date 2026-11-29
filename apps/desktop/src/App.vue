<script setup lang="ts">
import { useAppInfo } from './useAppInfo';

const { info, error } = useAppInfo();
</script>

<template>
  <main class="shell">
    <section class="card" aria-labelledby="app-title">
      <h1 id="app-title">Nakama</h1>
      <p v-if="info" class="info" data-test="app-info">
        {{ info.name }} <span class="version">{{ info.version }}</span>
      </p>
      <p v-else-if="error" class="error" role="alert">{{ error }}</p>
    </section>
  </main>
</template>

<style scoped>
.shell {
  display: grid;
  min-height: 100vh;
  place-items: center;
  padding: 32px;
  background: var(--color-bg);
}

.card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 280px;
  padding: 20px 24px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.info,
.error {
  color: var(--color-muted);
}

.version {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
}
</style>
