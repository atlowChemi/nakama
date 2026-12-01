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

/**
 * How a source's connection looks: a tone (color) and a shape, so the state never rests on color
 * alone, in the language of the session status dots (solid, ring, hollow).
 */
export type SourceTone = 'connected' | 'attention' | 'off';
export type SourceShape = 'solid' | 'ring-dot' | 'ring' | 'dash';

/** One line of the sidebar's "Connections" footer: one source and its connection. */
export interface SourceLine {
  /** The source, as shown: "Claude Code". */
  readonly name: string;
  /** Its state, as shown under the name: "Connected · hooks", "Needs attention". */
  readonly detail: string;
  readonly tone: SourceTone;
  readonly shape: SourceShape;
  /** The state in a sentence, for the rail's tooltip: "Claude Code connected". */
  readonly summary: string;
  /** What the line's link does, when something needs doing: it opens the Connect review. */
  readonly action: string | null;
}

const NAME = 'Claude Code';

const CHECKING: SourceLine = {
  name: NAME,
  detail: 'Checking…',
  tone: 'off',
  shape: 'dash',
  summary: 'Checking Claude Code',
  action: null,
};

const COULD_NOT_CHECK: SourceLine = {
  name: NAME,
  detail: 'Couldn’t check',
  tone: 'off',
  shape: 'dash',
  summary: 'Couldn’t check Claude Code',
  action: null,
};

const BLOCKED: SourceLine = {
  name: NAME,
  detail: 'Hooks blocked',
  tone: 'attention',
  shape: 'ring-dot',
  summary: 'Claude Code won’t run Nakama’s hooks',
  action: 'Review',
};

// Connected, but Claude Code's new sessions send nothing (Q40): the fix is in Claude Code's
// settings (`/doctor`), which Home's attention block says, so the line has no link.
const NOT_REPORTING: SourceLine = {
  name: NAME,
  detail: 'May not be reporting',
  tone: 'attention',
  shape: 'ring-dot',
  summary: 'Claude Code may not be reporting',
  action: null,
};

const CLAUDE_CODE: Readonly<Record<ConnectionStatus['state'], SourceLine>> = {
  connected: {
    name: NAME,
    detail: 'Connected · hooks',
    tone: 'connected',
    shape: 'solid',
    summary: 'Claude Code connected',
    action: null,
  },
  // The launch check (INS-4) could not repair Nakama's entries: Connect reviews and rewrites them.
  needs_repair: {
    name: NAME,
    detail: 'Needs attention',
    tone: 'attention',
    shape: 'ring-dot',
    summary: 'Claude Code needs attention',
    action: 'Review and reconnect',
  },
  not_connected: {
    name: NAME,
    detail: 'Not connected',
    tone: 'off',
    shape: 'ring',
    summary: 'Claude Code not connected',
    action: 'Connect Claude Code',
  },
  error: COULD_NOT_CHECK,
};

/**
 * The footer's lines from the installer's status. Claude Code is the only source so far; OpenCode
 * and the others add their lines as their plans connect them.
 *
 * Hooks blocked by a setting (INS-5) win over every state: connected or not, Claude Code would not
 * run them. The Connect review explains which file blocks them. A connected Claude Code whose
 * sessions send nothing (INS-9) needs attention too.
 */
export function sourceLines(
  status: ConnectionStatus | null,
  error: InstallerError | null,
): readonly SourceLine[] {
  if (!status) return [error ? COULD_NOT_CHECK : CHECKING];
  if (status.blocked.length > 0) return [BLOCKED];
  if (status.state === 'connected' && status.reporting.state === 'not_reporting') {
    return [NOT_REPORTING];
  }
  return [CLAUDE_CODE[status.state]];
}

/** The rail's tooltip for a source: its state, and what its link does. */
export function sourceTooltip(line: SourceLine): string {
  return line.action ? `${line.summary}. ${line.action}` : line.summary;
}
