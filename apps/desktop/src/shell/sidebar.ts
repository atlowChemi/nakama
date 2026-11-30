import { type Ref, ref, watch } from 'vue';

import type { ConnectionStatus, InstallerError, SessionSummary } from '../bindings';
import { ROUTES, type RouteName, type Section } from './router';
import { readPreference, STORAGE_KEYS, writePreference } from './storage';

export interface NavItem {
  readonly section: Section;
  readonly label: string;
  readonly route: RouteName;
}

/** The sidebar's screens, top to bottom (PRD 06, FR-9). Settings sits apart, at the bottom. */
export const NAV_ITEMS: readonly NavItem[] = [
  { section: 'home', label: 'Home', route: ROUTES.home },
  { section: 'summary', label: 'Summary', route: ROUTES.summary },
  { section: 'agents', label: 'Agents', route: ROUTES.agents },
  { section: 'usage', label: 'Usage', route: ROUTES.usage },
  { section: 'stats', label: 'Stats', route: ROUTES.stats },
];

export const SETTINGS_ITEM: NavItem = {
  section: 'settings',
  label: 'Settings',
  route: ROUTES.settings,
};

/**
 * Whether the sidebar is collapsed to its icon rail: read from the saved choice, and saved again on
 * every change, so it survives a restart (PRD 06, AC-5).
 */
export function useSidebarCollapsed(): { collapsed: Ref<boolean>; toggle: () => void } {
  const collapsed = ref(readPreference(STORAGE_KEYS.sidebarCollapsed) === 'true');
  watch(collapsed, (value) => {
    writePreference(STORAGE_KEYS.sidebarCollapsed, String(value));
  });
  return {
    collapsed,
    toggle: () => {
      collapsed.value = !collapsed.value;
    },
  };
}

/** The sidebar toggle's name: what pressing it does. */
export function toggleLabel(collapsed: boolean): string {
  return collapsed ? 'Expand sidebar' : 'Collapse sidebar';
}

/** How many sessions need you, for Home's badge. Idle and Unread never count. */
export function needsYouCount(sessions: readonly SessionSummary[]): number {
  return sessions.reduce((count, session) => count + (session.status === 'needs_you' ? 1 : 0), 0);
}

/**
 * Home's accessible name with its badge, so the count is heard as well as seen. It starts with the
 * visible label, so voice control ("click Home") matches it.
 */
export function homeLabel(count: number): string {
  if (count === 0) return 'Home';
  return `Home, ${count} ${count === 1 ? 'session needs' : 'sessions need'} you`;
}

/** The most the badge shows; more reads "99+" (the name says the exact count). */
export const BADGE_MAX = 99;

/** The badge's text. */
export function badgeText(count: number): string {
  return count > BADGE_MAX ? `${BADGE_MAX}+` : String(count);
}

/** One line of the sidebar's "Connected" footer. */
export type SourceLine =
  | { readonly kind: 'checking' }
  | {
      readonly kind: 'connected';
      readonly name: string;
      readonly via: string;
      readonly note: string | null;
    }
  | { readonly kind: 'attention'; readonly name: string; readonly note: string }
  | { readonly kind: 'none' }
  | { readonly kind: 'error'; readonly text: string };

const COULD_NOT_CHECK: SourceLine = { kind: 'error', text: 'Couldn’t check Claude Code' };

const CLAUDE_CODE: Readonly<Record<ConnectionStatus['state'], SourceLine>> = {
  connected: { kind: 'connected', name: 'Claude Code', via: 'hooks', note: null },
  // The launch check (INS-4) could not repair Nakama's entries: Connect reviews and rewrites them.
  needs_repair: { kind: 'attention', name: 'Claude Code', note: 'Needs attention' },
  not_connected: { kind: 'none' },
  error: COULD_NOT_CHECK,
};

/**
 * The footer's lines from the installer's status. Claude Code is the only source so far; OpenCode
 * and the others add their lines as their plans connect them.
 *
 * TODO(INS-5, #181): show `blocked` (managed settings that stop hooks) once the status reports it.
 */
export function sourceLines(
  status: ConnectionStatus | null,
  error: InstallerError | null,
): readonly SourceLine[] {
  if (status) return [CLAUDE_CODE[status.state]];
  return [error ? COULD_NOT_CHECK : { kind: 'checking' }];
}
