import { getCurrentScope, nextTick, onScopeDispose, type Ref, ref } from 'vue';
import type { Router } from 'vue-router';

import { events } from './bindings';
import { listenInScope } from './installer/connection';
import { focusMain } from './shell/mainFocus';
import { ROUTES } from './shell/router';

export interface Navigation {
  /** Whether the Disconnect confirmation is open. */
  readonly disconnecting: Readonly<Ref<boolean>>;
  /** A short message for Home after Connect or Disconnect; null when there is none. */
  readonly notice: Readonly<Ref<string | null>>;
  /** Opens the Connect review, closing the Disconnect confirmation. Ignored while busy. */
  readonly openConnect: () => void;
  /** Opens the Disconnect confirmation, leaving the Connect review. Ignored while busy. */
  readonly openDisconnect: () => void;
  /** Closes the Disconnect confirmation and gives focus back to what opened it. */
  readonly closeDisconnect: () => void;
  /** Back to Home, with `notice` to show there (or none). */
  readonly home: (notice?: string | null) => void;
  readonly dismissNotice: () => void;
  /** Set by the open review while a confirm runs: it must stay open until the outcome is in. */
  readonly setBusy: (busy: boolean) => void;
}

export const CONNECTED_NOTICE =
  'Claude Code is connected. New sessions show up as they start, and open ones from their next event.';
export const DISCONNECTED_NOTICE =
  'Claude Code is disconnected. Nakama’s hooks and guard script are removed.';

/**
 * The Connect and Disconnect flows on top of the router: the Connect review is the `connect` route,
 * and the Disconnect confirmation opens over whatever screen is shown. They are reached from the
 * sidebar's footer, Home's empty state and the app menu (through `connection_menu_picked`) until
 * INS-7a moves them into Settings › Integrations.
 *
 * Only one review is open at a time: the backend keeps only the newest preview, so opening one
 * closes the other (whose preview is dropped), and nothing leaves the review while a confirm runs.
 */
export function useNavigation(router: Router): Navigation {
  const disconnecting = ref(false);
  const notice = ref<string | null>(null);
  let busy = false;
  let opener: HTMLElement | null = null;

  function openConnect(): void {
    if (busy) return;
    disconnecting.value = false;
    notice.value = null;
    void router.push({ name: ROUTES.connect });
  }

  function openDisconnect(): void {
    if (busy) return;
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    notice.value = null;
    // Leaving the review drops its preview, which the backend would replace anyway.
    if (router.currentRoute.value.name === ROUTES.connect) {
      void router.replace({ name: ROUTES.home });
    }
    disconnecting.value = true;
  }

  function closeDisconnect(): void {
    disconnecting.value = false;
    busy = false;
    const target = opener;
    opener = null;
    // After the page behind stops being inert. Without an opener to return to (the app menu
    // opened it), focus goes to the main area, so the keyboard still scrolls the screen.
    void nextTick(() => {
      if (target?.isConnected && target !== document.body) target.focus();
      else focusMain();
    });
  }

  // The review stays open until a running confirm reports its outcome.
  const stopGuard = router.beforeEach((_to, from) => !(busy && from.name === ROUTES.connect));
  // A notice belongs to the Home it was shown on.
  const stopAfter = router.afterEach((to, _from, failure) => {
    if (!failure && to.name !== ROUTES.home) notice.value = null;
  });
  if (getCurrentScope()) {
    onScopeDispose(() => {
      stopGuard();
      stopAfter();
    });
  }

  listenInScope(() =>
    events.connectionMenuPicked.listen((event) => {
      if (event.payload.action === 'connect') openConnect();
      else openDisconnect();
    }),
  );

  return {
    disconnecting,
    notice,
    openConnect,
    openDisconnect,
    closeDisconnect,
    home: (message = null) => {
      busy = false;
      notice.value = message;
      void router.push({ name: ROUTES.home });
    },
    dismissNotice: () => {
      notice.value = null;
    },
    setBusy: (value) => {
      busy = value;
    },
  };
}
