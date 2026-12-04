/**
 * The window's own preferences (appearance, sidebar collapse, last screen), kept in the webview's
 * local storage. WKWebView keeps it per app across restarts, and reading it is synchronous, so the
 * saved theme applies before the first paint.
 *
 * Every read and write tolerates a storage that is missing or throws (a private window, a quota):
 * the window then uses its defaults and forgets the choice at quit.
 */

/** Every key the shell stores, in one place so they never collide. */
export const STORAGE_KEYS = {
  appearance: 'nakama.appearance',
  sidebarCollapsed: 'nakama.sidebar.collapsed',
  lastScreen: 'nakama.lastScreen',
  /** The Agents screen's session list hidden beside an open conversation (CNV-7). */
  agentsListHidden: 'nakama.agents.listHidden',
  /** The Agents screen's details rail open beside the conversation on a wide window (CNV-7). */
  agentsRailOpen: 'nakama.agents.railOpen',
} as const;

export type StorageKey = (typeof STORAGE_KEYS)[keyof typeof STORAGE_KEYS];

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** The stored value, or null when there is none or storage is unavailable. */
export function readPreference(key: StorageKey): string | null {
  try {
    return storage()?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

/** Stores a value; a failure only means the choice is not remembered. */
export function writePreference(key: StorageKey, value: string): void {
  try {
    storage()?.setItem(key, value);
  } catch {
    // Not remembered; the window keeps working with the value in memory.
  }
}
