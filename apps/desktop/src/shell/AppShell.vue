<script setup lang="ts">
import { RouterView } from 'vue-router';

import DisconnectDialog from '../screens/connect/DisconnectDialog.vue';
import AppSidebar from './AppSidebar.vue';
import { useAppShell } from './useAppShell';

const { navigation, disconnected, collapsed, toggleSidebar, needsYou, sources } = useAppShell();
const { disconnecting } = navigation;
</script>

<template>
  <!-- The window: the sidebar beside the current screen. Everything behind the Disconnect
       confirmation is inert while it is open. -->
  <div class="shell" :class="{ 'shell--rail': collapsed }" :inert="disconnecting">
    <div class="shell-side">
      <AppSidebar
        :collapsed
        :needs-you="needsYou"
        :sources
        @toggle="toggleSidebar"
        @connect="navigation.openConnect"
      />
    </div>
    <main class="shell-main">
      <RouterView />
      <!-- Tooltips of the screens: outside RouterView, so changing screens never touches them. -->
      <div data-tooltip-layer></div>
    </main>
  </div>
  <DisconnectDialog
    v-if="disconnecting"
    @cancel="navigation.closeDisconnect"
    @disconnected="disconnected"
    @busy="navigation.setBusy"
  />
</template>

<style scoped>
.shell {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  min-height: 100vh;
  background: var(--color-bg);
}

/* The sidebar stays in view while the screen scrolls. */
.shell-side {
  position: sticky;
  top: 0;
  height: 100vh;
}

.shell-main {
  min-width: 0;
}
</style>
