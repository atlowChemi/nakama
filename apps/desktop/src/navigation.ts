import { type Ref, ref } from 'vue';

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
  readonly openConnect: () => void;
  readonly openDisconnect: () => void;
  readonly closeDisconnect: () => void;
  /** Back to Home, with `notice` to show there (or none). */
  readonly home: (notice?: string | null) => void;
  readonly dismissNotice: () => void;
}

export const CONNECTED_NOTICE =
  'Claude Code is connected. New sessions show up as they start, and open ones from their next event.';
export const DISCONNECTED_NOTICE =
  'Claude Code is disconnected. Nakama’s hooks and guard script are removed.';

/**
 * The window's minimal navigation: Home, or the Connect review screen, and the Disconnect
 * confirmation over either. Temporary, like its entry points (Home's empty state and the app
 * menu, through `connection_menu_picked`): SHL-2 brings the router and sidebar, INS-7a moves
 * Connect and Disconnect into Settings.
 */
export function useNavigation(): Navigation {
  const view = ref<View>('home');
  const disconnecting = ref(false);
  const notice = ref<string | null>(null);

  function openConnect(): void {
    disconnecting.value = false;
    notice.value = null;
    view.value = 'connect';
  }

  function openDisconnect(): void {
    notice.value = null;
    disconnecting.value = true;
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
    closeDisconnect: () => {
      disconnecting.value = false;
    },
    home: (message = null) => {
      view.value = 'home';
      notice.value = message;
    },
    dismissNotice: () => {
      notice.value = null;
    },
  };
}
