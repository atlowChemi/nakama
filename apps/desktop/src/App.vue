<script setup lang="ts">
import type { ConnectionStatus } from './bindings';
import { useConnection } from './installer/connection';
import { CONNECTED_NOTICE, DISCONNECTED_NOTICE, useNavigation } from './navigation';
import ConnectScreen from './screens/connect/ConnectScreen.vue';
import DisconnectDialog from './screens/connect/DisconnectDialog.vue';
import HomeScreen from './screens/home/HomeScreen.vue';

const { connection, set } = useConnection();
const nav = useNavigation();
const { view, disconnecting, notice } = nav;

function connected(status: ConnectionStatus): void {
  set(status);
  nav.home(CONNECTED_NOTICE);
}

function disconnected(status: ConnectionStatus): void {
  set(status);
  nav.closeDisconnect();
  nav.home(DISCONNECTED_NOTICE);
}
</script>

<template>
  <!--
    Home is the main view until SHL-2 puts the window shell (sidebar, routes) around it. The
    Connect review screen and the Disconnect confirmation are reached from Home's empty state and
    the app menu for now (temporary until SHL-2 and INS-7a).
  -->
  <main class="app-main" :inert="disconnecting">
    <ConnectScreen
      v-if="view === 'connect'"
      @cancel="nav.home()"
      @connected="connected"
      @busy="nav.setBusy"
    />
    <HomeScreen
      v-else
      :connection
      :notice
      @connect="nav.openConnect"
      @dismiss-notice="nav.dismissNotice"
    />
  </main>
  <DisconnectDialog
    v-if="disconnecting"
    @cancel="nav.closeDisconnect"
    @disconnected="disconnected"
    @busy="nav.setBusy"
  />
</template>

<style scoped>
.app-main {
  min-height: 100vh;
  background: var(--color-bg);
}
</style>
