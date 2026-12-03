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

/** A filter chip: every session, the Unread ones, or the sessions in one status. */
export type AgentFilter = 'all' | 'unread' | SessionStatus;

/**
 * The chips, in the order the design shows them: Unread between Working and Idle (SHL-D2 board),
 * and Ended after Idle (spec question Q81).
 */
export const FILTERS: readonly { readonly id: AgentFilter; readonly label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'needs_you', label: 'Needs you' },
  { id: 'working', label: 'Working' },
  { id: 'unread', label: 'Unread' },
  { id: 'idle', label: 'Idle' },
  { id: 'ended', label: 'Ended' },
];

/**
 * Whether `session` shows under `filter`. All shows every session, Ended ones last (Q81). Unread
 * shows the sessions with a message you have not seen (PRD 08 FR-2a), and Idle the other Idle
 * ones, as the rows show them: each session is under exactly one chip besides All.
 */
export function inFilter(session: SessionSummary, filter: AgentFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'unread') return session.unread;
  if (filter === 'idle') return session.status === 'idle' && !session.unread;
  return session.status === filter;
}

/** How many sessions each chip shows. */
export type FilterCounts = Readonly<Record<AgentFilter, number>>;

/** Each chip's count: exactly the rows it shows (PRD 08 AC-5). */
export function filterCounts(sessions: readonly SessionSummary[]): FilterCounts {
  const counts: Record<AgentFilter, number> = {
    all: 0,
    needs_you: 0,
    working: 0,
    unread: 0,
    idle: 0,
    ended: 0,
  };
  for (const session of sessions) {
    for (const { id } of FILTERS) if (inFilter(session, id)) counts[id] += 1;
  }
  return counts;
}

/**
 * The chips to show, with their counts: every one, except Unread while it has nothing and is not
 * the chip in effect (SHL-D2 board), so the row of chips does not change for most people, and the
 * chip in effect never goes from under the pointer. `keepUnread` keeps it at zero too: while the
 * user points at or works in the list, the chips hold their places as the rows do (PRD 07 FR-8).
 */
export function shownChips(
  counts: FilterCounts,
  filter: AgentFilter,
  keepUnread = false,
): { readonly id: AgentFilter; readonly label: string; readonly count: number }[] {
  return FILTERS.filter(
    ({ id }) => id !== 'unread' || counts.unread > 0 || filter === 'unread' || keepUnread,
  ).map(({ id, label }) => ({ id, label, count: counts[id] }));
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
   * While it needs you: whether the wait the preview shows (the oldest) is a sub-agent's, and how
   * many more waits there are. Each wait is a card of its own on Home (Q53); the row names one.
   */
  readonly subAgent: boolean;
  readonly moreWaits: number;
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

/**
 * Rows already built, by the summary they were built from. `useSessions` keeps a summary object
 * until that session changes, so on each update only the changed sessions' rows are built again,
 * and the others stay identical (their row components do not render again).
 */
const ROWS = new WeakMap<SessionSummary, AgentRow>();

/** The row of one session. */
export function agentRow(session: SessionSummary): AgentRow {
  const cached = ROWS.get(session);
  if (cached) return cached;
  const row = buildRow(session);
  ROWS.set(session, row);
  return row;
}

function buildRow(session: SessionSummary): AgentRow {
  const display = rowStatus(session);
  const waits = session.status === 'needs_you' ? waitsOf(session) : [];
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
    subAgent: (waits[0]?.agent_id ?? null) !== null,
    moreWaits: Math.max(waits.length - 1, 0),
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
  unread: {
    title: 'Nothing unread',
    hint: 'Sessions whose agent posted a message you have not seen show up here.',
  },
  idle: { title: 'Nothing idle', hint: 'Sessions that finished their turn show up here.' },
  ended: {
    title: 'Nothing ended',
    hint: 'Sessions that ended show up here until Nakama’s retention removes them.',
  },
};

/**
 * How many Ended rows the list shows at first, and adds with each "Show more ended": ended
 * sessions pile up (every `/clear` ends one, and retention keeps them for days), and each row
 * keeps a live time. They sort last, so the cap never hides a live session.
 */
export const ENDED_PAGE = 50;

/** "Show 50 more ended": the button under a list that leaves Ended rows out. */
export function moreEndedText(hidden: number): string {
  return `Show ${Math.min(hidden, ENDED_PAGE)} more ended`;
}

/**
 * The rows to show from `rows` (in list order, Ended last): every row that has not ended, and the
 * first `limit` Ended ones, or through the `selected` row when it is further down (a link to it
 * shows it). `hidden` counts the Ended rows left out.
 */
export function capEnded(
  rows: readonly AgentRow[],
  limit: number,
  selected: string | null,
): { shown: readonly AgentRow[]; hidden: number } {
  const firstEnded = rows.findIndex((row) => row.status === 'ended');
  if (firstEnded === -1) return { shown: rows, hidden: 0 };
  const through = rows.findIndex((row) => row.id === selected);
  const end = Math.max(firstEnded + limit, through + 1);
  if (end >= rows.length) return { shown: rows, hidden: 0 };
  return { shown: rows.slice(0, end), hidden: rows.length - end };
}

/** A row as shown, and whether it has left the list while the hold kept it in place. */
export interface ShownRow {
  readonly row: AgentRow;
  readonly left: boolean;
}

/**
 * What the list shows next, from what it `shown` and the `live` rows (in order). Without a hold,
 * exactly the live rows. While `held` (the pointer or focus is in the list), no row moves: every
 * shown row keeps its place, updated when its session is still in the list and marked as left
 * when it is not (it changed status out of the chip, or was removed), and new rows join at the
 * end (PRD 07 FR-8, as Home's Needs you cards). A row that left still shows its session as it
 * now is, from `latest`, while Nakama has it.
 */
export function holdRows(
  shown: readonly ShownRow[],
  live: readonly AgentRow[],
  held: boolean,
  latest: (id: string) => AgentRow | undefined = () => undefined,
): ShownRow[] {
  if (!held) return live.map((row) => ({ row, left: false }));
  const byId = new Map(live.map((row) => [row.id, row]));
  const kept = shown.map((item) => {
    const current = byId.get(item.row.id);
    if (current) return { row: current, left: false };
    return { row: latest(item.row.id) ?? item.row, left: true };
  });
  const shownIds = new Set(shown.map((item) => item.row.id));
  const added = live.filter((row) => !shownIds.has(row.id)).map((row) => ({ row, left: false }));
  return [...kept, ...added];
}

/** "+2 more" after a Needs you row's ask: the session's other waits, each a card on Home (Q53). */
export function moreWaitsText(count: number): string {
  return `+${count} more`;
}

/** What screen readers hear for {@link moreWaitsText}: "2 more waits". */
export function moreWaitsLabel(count: number): string {
  return `${count} more ${count === 1 ? 'wait' : 'waits'}`;
}

/** What a row that left the list shows in place of its time, while the hold keeps it. */
export const LEFT_LABEL = 'Left';

/** What screen readers hear on a row that left the list, while the hold keeps it. */
export const LEFT_NOTE = 'Left this list. It goes once the pointer or focus leaves the list.';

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
