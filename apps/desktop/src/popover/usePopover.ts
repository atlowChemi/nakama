import { computed, type ComputedRef, getCurrentScope, onScopeDispose, type Ref } from 'vue';

import { commands, type Destination, events, type SessionsError } from '../bindings';
import { listenInScope, useConnection } from '../installer/connection';
import type { ConnectionState } from '../screens/home/projects';
import { useSessions } from '../sessions/useSessions';
import { needsYouCount, type PopoverRow, popoverRows, quietLine } from './rows';

export interface Popover {
  /** One row per wait, oldest first. */
  readonly rows: ComputedRef<readonly PopoverRow[]>;
  /** The menu bar's number: sessions that need you. */
  readonly count: ComputedRef<number>;
  /** What is working and idle, for the empty state. */
  readonly quiet: ComputedRef<string>;
  readonly connection: ComputedRef<ConnectionState>;
  /** True until the first list arrives or fails. */
  readonly loading: Readonly<Ref<boolean>>;
  readonly error: Readonly<Ref<SessionsError | null>>;
  /** Opens a row's session in the window. */
  readonly open: (row: PopoverRow) => void;
  /** Opens the window as it was (Open Nakama, ⌘O). */
  readonly openApp: () => void;
  /** Opens the window on Connect. */
  readonly connect: () => void;
  /** Closes the popover, giving focus back to the app that was in front (Esc). */
  readonly close: () => void;
  readonly quit: () => void;
}

/** A command the popover sends; a failure (no backend, as in a story) is only logged. */
function send(action: Promise<unknown>): void {
  action.catch((error: unknown) => {
    console.warn('popover: the command failed', error);
  });
}

function openOn(destination: Destination | null): void {
  send(commands.popoverOpen(destination));
}

/**
 * The menu bar popover's state, kept live (PRD 06 FR-5, "Done when: the popover reflects Needs you
 * sessions live"): the sessions and the connection, as the window gets them, and what its buttons
 * do. Call it in the popover's root component.
 */
export function usePopover(): Popover {
  const { sessions, loading, error } = useSessions();
  const { connection } = useConnection();
  return {
    rows: computed(() => popoverRows(sessions.value)),
    count: computed(() => needsYouCount(sessions.value)),
    quiet: computed(() => quietLine(sessions.value)),
    connection,
    loading,
    error,
    open: (row) => {
      openOn({ kind: 'session', session: row.key });
    },
    openApp: () => {
      openOn(null);
    },
    connect: () => {
      openOn({ kind: 'connect' });
    },
    close: () => {
      send(commands.popoverClose());
    },
    quit: () => {
      send(commands.popoverQuit());
    },
  };
}

/**
 * The popover's keys wherever focus is in it: Esc closes it and ⌘O opens Nakama. (Arrows and
 * Return belong to the list; see NeedsPopover.)
 */
export function usePopoverKeys(popover: Pick<Popover, 'close' | 'openApp'>): void {
  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented) return;
    if (event.key === 'Escape' && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      popover.close();
    } else if (
      event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === 'o'
    ) {
      event.preventDefault();
      popover.openApp();
    }
  }
  window.addEventListener('keydown', onKeydown);
  if (getCurrentScope()) {
    onScopeDispose(() => {
      window.removeEventListener('keydown', onKeydown);
    });
  }
}

/** Calls `then` each time the backend shows the popover. */
export function onPopoverShown(then: () => void): void {
  listenInScope(() => events.popoverShown.listen(then));
}
