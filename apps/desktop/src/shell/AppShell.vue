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
    <!-- Focusable from script only (tabindex -1): it takes focus after each route change, so the
         keyboard scrolls it. See mainFocus.ts. -->
    <main class="shell-main" tabindex="-1" data-main>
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
/*
 * The window as one fixed-height row: the sidebar fills its height and never moves, and only the
 * main area scrolls, with its own scrollbar. The sidebar scrolls inside itself only if the window
 * is too short for it (the 800 x 560 minimum still fits it).
 */
.shell {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr);
  height: 100%;
  overflow: hidden;
  background: var(--color-bg);
}

.shell-side {
  min-height: 0;
}

.shell-main {
  min-width: 0;
  min-height: 0;
  overflow: auto;
  /* Its scroll ends here: at the top or bottom it never chains to the page (which would bounce
     the whole window, sidebar included). Its own bounce moves only its content. */
  overscroll-behavior: contain;
}

/* Focused from script so the keyboard scrolls it; a ring around the whole screen would only
   distract, and the controls inside keep theirs. */
.shell-main:focus {
  outline: none;
}
</style>
