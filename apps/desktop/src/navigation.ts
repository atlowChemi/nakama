import { nextTick, type Ref, ref } from 'vue';

import { events } from './bindings';
import { listenInScope } from './installer/connection';

/** The views the window shows until SHL-2 adds the shell and its routes. */
export type View = 'home' | 'connect';

export interface Navigation {
  readonly view: Readonly<Ref<View>>;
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
 * The window's minimal navigation: Home, or the Connect review screen, and the Disconnect
 * confirmation over Home. Temporary, like its entry points (Home's empty state and the app menu,
 * through `connection_menu_picked`): SHL-2 brings the router and sidebar, INS-7a moves Connect and
 * Disconnect into Settings.
 *
 * Only one review is open at a time: the backend keeps only the newest preview, so opening one
 * closes the other (whose preview is dropped), and neither opens while a confirm runs.
 */
export function useNavigation(): Navigation {
  const view = ref<View>('home');
  const disconnecting = ref(false);
  const notice = ref<string | null>(null);
  let busy = false;
  let opener: HTMLElement | null = null;

  function openConnect(): void {
    if (busy) return;
    disconnecting.value = false;
    notice.value = null;
    view.value = 'connect';
  }

  function openDisconnect(): void {
    if (busy) return;
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    notice.value = null;
    view.value = 'home';
    disconnecting.value = true;
  }

  function closeDisconnect(): void {
    disconnecting.value = false;
    busy = false;
    const target = opener;
    opener = null;
    // After the page behind stops being inert.
    void nextTick(() => {
      if (target?.isConnected) target.focus();
    });
  }

  listenInScope(() =>
    events.connectionMenuPicked.listen((event) => {
      if (event.payload.action === 'connect') openConnect();
      else openDisconnect();
    }),
  );

  return {
    view,
    disconnecting,
    notice,
    openConnect,
    openDisconnect,
    closeDisconnect,
    home: (message = null) => {
      busy = false;
      view.value = 'home';
      notice.value = message;
    },
    dismissNotice: () => {
      notice.value = null;
    },
    setBusy: (value) => {
      busy = value;
    },
  };
}
