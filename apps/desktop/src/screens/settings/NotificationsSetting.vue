<script setup lang="ts">
import { computed } from 'vue';

import { notificationsView, useNotifications } from './notifications';

const { permission, refused, busy, act } = useNotifications();
const view = computed(() => notificationsView(permission.value, refused.value));
</script>

<template>
  <div class="notifications" data-test="notifications-setting">
    <h2 id="notifications-heading" class="notifications-heading">Notifications</h2>
    <p class="notifications-text" data-test="notifications-text" aria-live="polite">
      {{ view.text }}
    </p>
    <button
      v-if="view.action"
      type="button"
      :class="['btn', { 'btn-primary': view.action.kind === 'request' }]"
      :aria-disabled="busy"
      :data-test="`notifications-${view.action.kind}`"
      @click="act(view.action.kind)"
    >
      {{ view.action.label }}
    </button>
  </div>
</template>

<style scoped>
.notifications {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 10px;
}

.notifications-heading {
  margin: 0;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
}

.notifications-text {
  margin: 0;
  color: var(--color-muted);
  font-size: var(--text-sm);
}
</style>
