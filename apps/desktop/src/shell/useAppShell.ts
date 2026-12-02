import { computed, getCurrentScope, onScopeDispose } from 'vue';
import { useRouter } from 'vue-router';

import type { ConnectionStatus } from '../bindings';
import { useConnection } from '../installer/connection';
import { CONNECTED_NOTICE, DISCONNECTED_NOTICE, useNavigation } from '../navigation';
import { useSessions } from '../sessions/useSessions';
import { provideShell } from './context';
import { useDestinations } from './destination';
import { useMainFocus } from './mainFocus';
import { rememberLastScreen } from './router';
import { needsYouCount, sourceLines, useSidebarCollapsed } from './sidebar';

/**
 * The window shell's state, for AppShell.vue: the connection, the Connect and Disconnect flows,
 * the sidebar (collapse, Home's badge, the "Connections" footer), focus on the main area, the
 * session a notification click or the menu bar popover opens, and the last screen remembered for
 * the next launch. Shares the connection and flows with the screens below (`useShell()`).
 */
export function useAppShell() {
  const router = useRouter();
  const connection = useConnection();
  const navigation = useNavigation(router);
  const { sessions } = useSessions();
  const sidebar = useSidebarCollapsed();

  // Where a notification click or the menu bar popover sends the window (a session, Connect).
  useDestinations(router, navigation);
  useMainFocus(router);
  const stopRemembering = rememberLastScreen(router);
  if (getCurrentScope()) onScopeDispose(stopRemembering);

  function connected(status: ConnectionStatus): void {
    connection.set(status);
    navigation.home(CONNECTED_NOTICE);
  }

  function disconnected(status: ConnectionStatus): void {
    connection.set(status);
    navigation.closeDisconnect();
    navigation.home(DISCONNECTED_NOTICE);
  }

  provideShell({ connection, navigation, connected });

  return {
    navigation,
    disconnected,
    collapsed: sidebar.collapsed,
    toggleSidebar: sidebar.toggle,
    needsYou: computed(() => needsYouCount(sessions.value)),
    sources: computed(() => sourceLines(connection.status.value, connection.error.value)),
  };
}
