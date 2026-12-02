import type { Router } from 'vue-router';

import { commands, events } from '../bindings';
import { listenInScope } from '../installer/connection';
import { ROUTES } from './router';

/**
 * Opens the session a notification click asked for (PRD 06 FR-7): when the backend says one was
 * clicked, and once as the window starts, since a click can launch Nakama before the webview loads.
 * The backend hands each click out once, so the two never open it twice.
 */
export function useOpenedSession(router: Router): void {
  async function openClicked(): Promise<void> {
    let session;
    try {
      session = await commands.takeOpenedSession();
    } catch {
      return;
    }
    if (!session) return;
    await router.push({
      name: ROUTES.session,
      params: { source: session.source, id: session.id },
    });
  }

  listenInScope(() => events.notificationOpened.listen(() => void openClicked()));
  void openClicked();
}
