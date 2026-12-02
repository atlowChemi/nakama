import type { Router } from 'vue-router';

import { commands, events } from '../bindings';
import { listenInScope } from '../installer/connection';
import type { Navigation } from '../navigation';
import { ROUTES } from './router';

/**
 * Opens the screen the menu bar popover asked for (PRD 06 FR-11): a session's conversation, or
 * Connect. The backend opens the window and keeps the destination until this page takes it: when
 * it says one is waiting, and once as the page starts (after the listener is in place), so a
 * destination set while the page loaded is not lost. Each is handed out once.
 */
export function useDestinations(router: Router, navigation: Pick<Navigation, 'openConnect'>): void {
  async function take(): Promise<void> {
    let destination;
    try {
      destination = await commands.takeDestination();
    } catch {
      // No backend (a browser, a story): nothing to take.
      return;
    }
    if (!destination) return;
    if (destination.kind === 'connect') {
      navigation.openConnect();
      return;
    }
    const { source, id } = destination.session;
    await router.push({ name: ROUTES.session, params: { source, id } });
  }

  // Listening first: a destination kept between the first look and the listener would be lost.
  listenInScope(() =>
    events.destinationRequested
      .listen(() => void take())
      .then((stop) => {
        void take();
        return stop;
      }),
  );
}
