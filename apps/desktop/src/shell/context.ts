import { inject, type InjectionKey, provide } from 'vue';

import type { ConnectionStatus } from '../bindings';
import type { Connection } from '../installer/connection';
import type { Navigation } from '../navigation';

/** What the shell shares with the screens it hosts: the connection and the Connect flow. */
export interface Shell {
  readonly connection: Connection;
  readonly navigation: Navigation;
  /** Connect applied: take the new status and go Home with the notice. */
  readonly connected: (status: ConnectionStatus) => void;
}

const SHELL: InjectionKey<Shell> = Symbol('shell');

/** Shares the shell with every screen below the calling component. */
export function provideShell(shell: Shell): void {
  provide(SHELL, shell);
}

/** The shell around the calling screen; throws outside one, which is a wiring bug. */
export function useShell(): Shell {
  const shell = inject(SHELL, null);
  if (!shell) throw new Error('useShell() needs the app shell (AppShell.vue) above it');
  return shell;
}
