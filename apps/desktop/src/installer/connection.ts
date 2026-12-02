import type { UnlistenFn } from '@tauri-apps/api/event';
import {
  computed,
  type ComputedRef,
  getCurrentScope,
  onScopeDispose,
  type Ref,
  shallowRef,
} from 'vue';

import { commands, type ConnectionStatus, events, type InstallerError } from '../bindings';
import type { ConnectionState } from '../screens/home/projects';

function isInstallerError(cause: unknown): cause is InstallerError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    'message' in cause &&
    typeof cause.message === 'string'
  );
}

/**
 * A failure as an `InstallerError`: the installer commands reject with one, while Tauri itself
 * rejects with a string (for example when there is no backend).
 */
export function toInstallerError(cause: unknown): InstallerError {
  if (isInstallerError(cause)) return cause;
  return {
    kind: 'other',
    message: cause instanceof Error ? cause.message : String(cause),
    path: null,
  };
}

const VIEWS: Record<ConnectionStatus['state'], ConnectionState> = {
  connected: 'connected',
  needs_repair: 'attention',
  not_connected: 'none',
  error: 'unknown',
};

/**
 * Home's view of the connection: `connected` once Nakama's entries are installed and current,
 * `quiet` when they are but Claude Code's new sessions send nothing (Q40), `attention` when they
 * are out of date and the launch check did not repair them, `none` when nothing is, and `unknown`
 * until the backend has answered or when it could not check.
 */
export function connectionFrom(status: ConnectionStatus | null): ConnectionState {
  if (!status) return 'unknown';
  if (status.state === 'connected' && status.reporting.state === 'not_reporting') return 'quiet';
  return VIEWS[status.state];
}

/**
 * Calls `listen` (a tauri-specta event's `listen`) for the current scope's lifetime. Outside a
 * scope it listens for good.
 */
export function listenInScope(listen: () => Promise<UnlistenFn>): void {
  void listenInScopeReady(listen);
}

/**
 * {@link listenInScope}, settling once the listener is registered (or could not be), for callers
 * that must not miss an event sent right after they look.
 */
export function listenInScopeReady(listen: () => Promise<UnlistenFn>): Promise<void> {
  let unlisten: UnlistenFn | null = null;
  let disposed = false;
  if (getCurrentScope()) {
    onScopeDispose(() => {
      disposed = true;
      unlisten?.();
      unlisten = null;
    });
  }
  return (async () => {
    try {
      const stop = await listen();
      if (disposed) stop();
      else unlisten = stop;
    } catch {
      // No event API (a plain browser): nothing to listen to.
    }
  })();
}

export interface Connection {
  /** The last status the backend reported; null until it answers. */
  readonly status: Readonly<Ref<ConnectionStatus | null>>;
  /** Home's view of it. */
  readonly connection: ComputedRef<ConnectionState>;
  /** Why the status could not be read. */
  readonly error: Readonly<Ref<InstallerError | null>>;
  /** Reads the status again. */
  readonly reload: () => Promise<void>;
  /** Takes a status a command already returned (a Connect or Disconnect that applied). */
  readonly set: (status: ConnectionStatus) => void;
}

/**
 * Whether Claude Code is connected, kept current: read through `installer_status`, then updated
 * by every `connection_changed` event (sent after a Connect or Disconnect applies). Call it in a
 * component's setup.
 */
export function useConnection(): Connection {
  const status = shallowRef<ConnectionStatus | null>(null);
  const error = shallowRef<InstallerError | null>(null);

  function set(next: ConnectionStatus): void {
    status.value = next;
    error.value = null;
  }

  async function reload(): Promise<void> {
    try {
      set(await commands.installerStatus());
    } catch (cause) {
      error.value = toInstallerError(cause);
    }
  }

  listenInScope(() =>
    events.connectionChanged.listen((event) => {
      set(event.payload.status);
    }),
  );
  void reload();

  return { status, connection: computed(() => connectionFrom(status.value)), error, reload, set };
}
