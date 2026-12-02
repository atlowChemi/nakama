import { getCurrentScope, onScopeDispose, type Ref, ref } from 'vue';

import { commands, type NotificationPermission } from '../../bindings';

/** What Settings › Notifications shows: a sentence and, when there is one, a button. */
export interface NotificationsView {
  readonly text: string;
  /** `request` turns notifications on; `settings` opens System Settings › Notifications. */
  readonly action: { readonly kind: 'request' | 'settings'; readonly label: string } | null;
}

const OPEN_SETTINGS = { kind: 'settings', label: 'Open System Settings' } as const;

/**
 * The view for a `permission`. `refused` is set once a request this session left notifications
 * off: macOS may answer without showing its dialog (SHL-P1), so the way on is System Settings.
 */
export function notificationsView(
  permission: NotificationPermission | null,
  refused = false,
): NotificationsView {
  switch (permission) {
    case null:
      return { text: 'Checking whether Nakama may notify you…', action: null };
    case 'allowed':
      return {
        text: 'On. Nakama notifies you when a session starts waiting on you. Change how they look in System Settings › Notifications.',
        action: OPEN_SETTINGS,
      };
    case 'denied':
      return {
        text: refused
          ? 'macOS did not turn notifications on. Allow Nakama in System Settings › Notifications.'
          : 'Off. Notifications for Nakama are turned off in System Settings › Notifications.',
        action: OPEN_SETTINGS,
      };
    case 'not_determined':
      return refused
        ? {
            text: 'macOS did not turn notifications on. Allow Nakama in System Settings › Notifications.',
            action: OPEN_SETTINGS,
          }
        : {
            text: 'Get a notification when a session starts waiting on you.',
            action: { kind: 'request', label: 'Turn on notifications' },
          };
    case 'unavailable':
      break;
  }
  return {
    text: 'Notifications work only in the app bundle. This build runs as a bare executable (pnpm tauri dev); build one with pnpm tauri build --debug --bundles app.',
    action: null,
  };
}

export interface Notifications {
  readonly permission: Readonly<Ref<NotificationPermission | null>>;
  /** Set once a request this session left notifications off. */
  readonly refused: Readonly<Ref<boolean>>;
  readonly busy: Readonly<Ref<boolean>>;
  /** Runs the view's action. */
  readonly act: (kind: 'request' | 'settings') => Promise<void>;
  readonly refresh: () => Promise<void>;
}

/**
 * The notification permission for Settings (PRD 06 FR-8). Read again whenever the window gets
 * focus, since the user changes it in System Settings.
 */
export function useNotifications(): Notifications {
  const permission = ref<NotificationPermission | null>(null);
  const refused = ref(false);
  const busy = ref(false);

  async function refresh(): Promise<void> {
    try {
      permission.value = await commands.notificationsStatus();
    } catch {
      permission.value = 'unavailable';
    }
  }

  async function act(kind: 'request' | 'settings'): Promise<void> {
    if (kind === 'settings') {
      try {
        await commands.notificationsOpenSettings();
      } catch {
        // Nothing to show: the button stays, and the text already says where to go.
      }
      return;
    }
    if (busy.value) return;
    busy.value = true;
    try {
      permission.value = await commands.notificationsRequest();
      refused.value = permission.value !== 'allowed';
    } finally {
      busy.value = false;
    }
  }

  const onFocus = (): void => {
    void refresh();
  };
  window.addEventListener('focus', onFocus);
  if (getCurrentScope()) {
    onScopeDispose(() => {
      window.removeEventListener('focus', onFocus);
    });
  }
  void refresh();

  return { permission, refused, busy, act, refresh };
}
