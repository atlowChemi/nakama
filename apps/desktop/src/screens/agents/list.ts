import { type DisplayStatus, STATUS_APPEARANCE } from '@nakama/ui/status/status';

import type { SessionKey, SessionStatus, SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import { needOf, waitsOf } from '../home/needs';
import {
  compareSessions,
  projectName,
  projectPath,
  rowStatus,
  sessionMeta,
  sessionTitle,
  type ToolLabel,
  toolLabel,
} from '../home/projects';

/**
 * The Agents screen's session list (PRD 08 FR-1, FR-2): filter chips with counts, the live count,
 * and one row per session. Pure functions, so the components only render. Rows reuse Home's rules
 * (order, title, tool label, the Needs you ask), so a session reads the same on both screens.
 *
 * Every string here that comes from a session (title, project, tool, ask, message) is agent
 * output: render it as text only, never as HTML.
 */

/** A filter chip: every session, or the sessions in one status. */
export type AgentFilter = 'all' | Exclude<SessionStatus, 'ended'>;

/** The chips, in the order the design shows them. */
export const FILTERS: readonly { readonly id: AgentFilter; readonly label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'needs_you', label: 'Needs you' },
  { id: 'working', label: 'Working' },
  { id: 'idle', label: 'Idle' },
];

/**
 * Whether `session` shows under `filter`. All shows every session, Ended ones included (spec
 * question Q81); a status chip shows that status only. Unread sessions are Idle: they show under
 * Idle, as Home counts them.
 */
export function inFilter(session: SessionSummary, filter: AgentFilter): boolean {
  return filter === 'all' || session.status === filter;
}

/** How many sessions each chip shows. */
export type FilterCounts = Readonly<Record<AgentFilter, number>>;

/** Each chip's count: exactly the rows it shows (PRD 08 AC-5). */
export function filterCounts(sessions: readonly SessionSummary[]): FilterCounts {
  const counts: Record<AgentFilter, number> = { all: 0, needs_you: 0, working: 0, idle: 0 };
  for (const session of sessions) {
    for (const { id } of FILTERS) if (inFilter(session, id)) counts[id] += 1;
  }
  return counts;
}

/** How many sessions are live: every one that has not ended. */
export function liveCount(sessions: readonly SessionSummary[]): number {
  return sessions.reduce((count, session) => count + (session.status === 'ended' ? 0 : 1), 0);
}

/** The header's live count, as on the board: "9 live". */
export function liveText(count: number): string {
  return `${count} live`;
}

/** One row of the list. */
export interface AgentRow {
  /** The session's {@link sessionId}: a stable key across updates. */
  readonly id: string;
  readonly key: SessionKey;
  readonly status: SessionStatus;
  readonly unread: boolean;
  /** The status as the row shows it: Unread on an Idle session with an unseen message. */
  readonly display: DisplayStatus;
  /** The status in words, as its pill on Home says it: "Needs you". */
  readonly statusLabel: string;
  /** As on Home: the custom title, Desktop's title, else the latest prompt. */
  readonly title: string;
  /** The project's name, as its card on Home shows it. */
  readonly project: string;
  /** The tool that reports the session, when it is not Claude Code (PRD 08 FR-2a). */
  readonly tool: ToolLabel | null;
  /** The app that launched the session, such as `Terminal`; null when it is not known. */
  readonly launcher: string | null;
  /** The one-line preview: the ask, the running tool, or the last message. */
  readonly preview: string;
  /**
   * The instant the time counts from, in epoch microseconds: when the status began, as on Home;
   * for an Unread row, when its newest message came.
   */
  readonly sinceUs: number;
}

/** Blank reads as none. */
function text(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed === undefined || trimmed === '' ? null : trimmed;
}

/** The ask of a session's oldest wait, as its Needs you card on Home words it. */
function askOf(session: SessionSummary): string | null {
  const wait = waitsOf(session)[0];
  if (!wait) return null;
  const need = needOf(session, wait, null);
  if (need.kind === 'question') return need.question;
  return [need.ask, need.summary ?? need.message].filter(Boolean).join(' · ');
}

/**
 * A row's preview (PRD 08 FR-1): what the session waits on while it needs you ("Wants to run Bash
 * · cargo add serde", or the question); the tool it is running and that call's summary while it
 * works ("Bash · go test ./engine"); else the start of the agent's last message. When none of
 * these is known, what the session last did, as Home's rows say it ("started a turn").
 */
export function previewOf(session: SessionSummary): string {
  if (session.status === 'needs_you') {
    const ask = askOf(session);
    if (ask) return ask;
  }
  if (session.running_tool) {
    return [session.running_tool.tool_name, text(session.running_tool.summary)]
      .filter(Boolean)
      .join(' · ');
  }
  if (session.status !== 'working') {
    const message = text(session.last_message_preview);
    if (message) return message;
  }
  return sessionMeta(session);
}

/** The row of one session. */
export function agentRow(session: SessionSummary): AgentRow {
  const display = rowStatus(session);
  return {
    id: sessionId(session.key),
    key: session.key,
    status: session.status,
    unread: session.unread,
    display,
    statusLabel: STATUS_APPEARANCE[display].label,
    title: sessionTitle(session),
    project: projectName(projectPath(session)),
    tool: toolLabel(session),
    launcher: text(session.launcher?.name),
    preview: previewOf(session),
    sinceUs:
      display === 'unread'
        ? (session.last_message_at ?? session.status_since)
        : session.status_since,
  };
}

/**
 * The rows `filter` shows, in Home's row order: most urgent status first (Needs you, Working,
 * Unread, Idle, Ended); the longest waiting first within Needs you and Working, the most recent
 * first within the rest. Status, not activity, orders them, so rows do not jump at every tool call.
 */
export function agentRows(sessions: readonly SessionSummary[], filter: AgentFilter): AgentRow[] {
  return sessions
    .filter((session) => inFilter(session, filter))
    .toSorted(compareSessions)
    .map(agentRow);
}

/** What the list says when a chip has no session to show. */
export const EMPTY_FILTER: Readonly<Record<AgentFilter, { title: string; hint: string }>> = {
  all: {
    title: 'No sessions yet',
    hint: 'Claude Code sessions, from the terminal or Claude Desktop, show up here as soon as they start.',
  },
  needs_you: {
    title: 'Nothing needs you',
    hint: 'Sessions waiting on a permission or a question show up here.',
  },
  working: { title: 'Nothing working', hint: 'Sessions running a turn show up here.' },
  idle: { title: 'Nothing idle', hint: 'Sessions that finished their turn show up here.' },
};

/** What the conversation area says until the conversation view is built (CNV-3). */
export const CONVERSATION = {
  pick: {
    title: 'Pick a session',
    hint: 'Its conversation shows here.',
  },
  coming: {
    title: 'The conversation comes in a later version',
    hint: 'Prompts, Claude’s messages and the tools it ran will show here, live.',
  },
  missing: {
    title: 'Nakama has no such session',
    hint: 'It may have been removed after it ended, or hidden by the ignore list.',
  },
} as const;

/** A session as the route names it: `#/agents/<source>/<id>`. Any strings, from the URL. */
export interface RoutedSession {
  readonly source: string;
  readonly id: string;
}

/** The selected session's id ({@link sessionId}), from the route's key; null for none. */
export function selectedId(session: RoutedSession | null | undefined): string | null {
  // sessionId's format, for a source the route does not check.
  return session ? `${session.source}:${session.id}` : null;
}
