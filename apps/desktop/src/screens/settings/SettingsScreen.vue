<script setup lang="ts">
import AppearanceSetting from './AppearanceSetting.vue';
import NotificationsSetting from './NotificationsSetting.vue';
</script>

<template>
  <div class="settings" data-test="settings">
    <header>
      <h1>Settings</h1>
    </header>
    <section class="settings-card" aria-label="Appearance">
      <AppearanceSetting />
    </section>
    <section class="settings-card" aria-labelledby="notifications-heading">
      <NotificationsSetting />
    </section>
    <p class="settings-later">
      Integrations and starting at login come to Settings in a later version. Until then, connect or
      disconnect Claude Code from the Nakama menu.
    </p>
  </div>
</template>

<style scoped>
.settings {
  display: flex;
  flex-direction: column;
  gap: 24px;
  max-width: 720px;
  padding: 28px 32px 48px;
}

.settings-card {
  padding: 20px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.settings-later {
  color: var(--color-muted);
  font-size: var(--text-sm);
}

@media (max-width: 600px) {
  .settings {
    padding: 20px 16px 32px;
  }
}
</style>
