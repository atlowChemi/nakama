import type {
  AttentionRequest,
  EventKind,
  SessionKey,
  SessionsError,
  SessionStatus,
  SessionSummary,
} from '../../bindings';

/**
 * The Projects section's model (PRD 07 FR-5): sessions grouped by working directory, each project
 * with a status summary. Pure functions, so the screen's components only render.
 *
 * Every string here that comes from a session (title, path, tool name, summary, end reason) is
 * agent output, so it is rendered as text only, never as HTML.
 */

/** Statuses from most to least urgent: the order of rows, projects and summary counts. */
export const STATUS_ORDER: readonly SessionStatus[] = ['needs_you', 'working', 'idle', 'ended'];

const STATUS_RANK: Readonly<Record<SessionStatus, number>> = {
  needs_you: 0,
  working: 1,
  idle: 2,
  ended: 3,
};

/** How a count reads in a project's summary, as on the design boards: "1 needs you · 2 working". */
const SUMMARY_LABEL: Readonly<Record<SessionStatus, string>> = {
  needs_you: 'needs you',
  working: 'working',
  idle: 'idle',
  ended: 'ended',
};

/** What a session last did, for the meta line when no tool runs. */
const EVENT_PHRASE: Readonly<Record<EventKind, string>> = {
  'session.started': 'started',
  'session.updated': 'updated',
  'session.ended': 'ended',
  'turn.started': 'started a turn',
  'tool.started': 'started a tool',
  'tool.finished': 'finished a tool',
  'attention.requested': 'waiting on you',
  'attention.resolved': 'got an answer',
  'turn.finished': 'finished turn',
  'turn.failed': 'turn failed',
};

/** The name of the group for sessions that reported no working directory. */
export const NO_DIRECTORY_NAME = 'No working directory';

const UNTITLED = 'Untitled session';

export type StatusCounts = Readonly<Record<SessionStatus, number>>;

export interface Project {
  /** Identifies the project across updates: its working directory, or '' for none. */
  readonly id: string;
  /** The directory's last segment, such as `nakama`. */
  readonly name: string;
  /** The directory as shown, with the home directory written `~`; null when there is none. */
  readonly path: string | null;
  /** Its sessions, most urgent first (see {@link compareSessions}). */
  readonly sessions: readonly SessionSummary[];
  readonly counts: StatusCounts;
  /** The counts as one line, most urgent first, such as "1 needs you · 2 working". */
  readonly summary: string;
}

/** `/a/b/` and `/a/b` are one directory. The root stays `/`. */
function trimSlashes(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  return trimmed === '' && path.startsWith('/') ? '/' : trimmed;
}

/** A directory's last segment, which names the project. */
export function projectName(cwd: string | null): string {
  if (cwd === null || cwd.trim() === '') return NO_DIRECTORY_NAME;
  const path = trimSlashes(cwd);
  if (path === '/') return '/';
  return path.slice(path.lastIndexOf('/') + 1) || path;
}

/** A directory as shown: inside the home directory it starts with `~`, as on the boards. */
export function displayPath(cwd: string, home: string | null): string {
  const path = trimSlashes(cwd);
  if (home === null || home === '') return path;
  const root = trimSlashes(home);
  if (root === '/') return path;
  if (path === root) return '~';
  if (path.startsWith(`${root}/`)) return `~${path.slice(root.length)}`;
  return path;
}

function compareKeys(a: SessionKey, b: SessionKey): number {
  return a.source.localeCompare(b.source) || a.id.localeCompare(b.id);
}

/**
 * Most urgent status first. Within Needs you and Working, the session that has been in it longest
 * comes first (as Needs you cards are oldest first); within Idle and Ended, the most recent. Ties
 * go by key, so the order is stable. Ordering by status time rather than last activity keeps rows
 * from jumping on every tool call.
 */
export function compareSessions(a: SessionSummary, b: SessionSummary): number {
  const byStatus = STATUS_RANK[a.status] - STATUS_RANK[b.status];
  if (byStatus !== 0) return byStatus;
  const longestFirst = a.status === 'needs_you' || a.status === 'working';
  const byTime = longestFirst ? a.status_since - b.status_since : b.status_since - a.status_since;
  return byTime || compareKeys(a.key, b.key);
}

/** Counts per status, every status present. */
export function countStatuses(sessions: readonly SessionSummary[]): StatusCounts {
  const counts: Record<SessionStatus, number> = { needs_you: 0, working: 0, idle: 0, ended: 0 };
  for (const session of sessions) counts[session.status] += 1;
  return counts;
}

/** "1 needs you · 2 working": the statuses that have sessions, most urgent first. */
export function summarize(counts: StatusCounts): string {
  return STATUS_ORDER.filter((status) => counts[status] > 0)
    .map((status) => `${counts[status]} ${SUMMARY_LABEL[status]}`)
    .join(' · ');
}

/**
 * Groups sessions into projects by working directory (`cwd`). Rows in a project are ordered by
 * {@link compareSessions}, and projects by their first row the same way, so the project with the
 * longest-waiting Needs you session comes first. Sessions without a directory form one group.
 */
export function groupProjects(
  sessions: readonly SessionSummary[],
  home: string | null = null,
): Project[] {
  const groups = new Map<string, SessionSummary[]>();
  for (const session of sessions) {
    const cwd = session.cwd?.trim() ? trimSlashes(session.cwd) : '';
    const group = groups.get(cwd);
    if (group) group.push(session);
    else groups.set(cwd, [session]);
  }

  const projects: Project[] = [];
  for (const [cwd, members] of groups) {
    const sorted = members.toSorted(compareSessions);
    const counts = countStatuses(sorted);
    projects.push({
      id: cwd,
      name: projectName(cwd === '' ? null : cwd),
      path: cwd === '' ? null : displayPath(cwd, home),
      sessions: sorted,
      counts,
      summary: summarize(counts),
    });
  }

  return projects.toSorted((a, b) => {
    const [first] = a.sessions;
    const [second] = b.sessions;
    const byFirst = first && second ? compareSessions(first, second) : 0;
    return byFirst || a.id.localeCompare(b.id);
  });
}

/** The row's title: the agent's title, else the start of the last prompt. */
export function sessionTitle(session: SessionSummary): string {
  // A blank title or prompt counts as none.
  const title = session.title?.trim();
  if (title) return title;
  const prompt = session.last_prompt_preview?.trim();
  if (prompt) return prompt;
  return UNTITLED;
}

function attentionPhrase(request: AttentionRequest): string {
  if (request.type === 'question') return 'asked a question';
  return request.tool_name ? `permission for ${request.tool_name}` : 'asked for permission';
}

/**
 * The row's meta line: what the session waits on while it needs you, else the tool it is running
 * with that call's summary ("Bash · cargo test"), else what it last did ("finished turn"). An
 * Ended row adds the end reason when the agent gave one. The launcher (FR-17) joins with ING-7.
 */
export function sessionMeta(session: SessionSummary): string {
  const parts: string[] = [];
  if (session.status === 'needs_you' && session.attention) {
    parts.push(attentionPhrase(session.attention.request));
  } else if (session.running_tool) {
    parts.push(session.running_tool.tool_name);
    const summary = session.running_tool.summary?.trim();
    if (summary) parts.push(summary);
  } else {
    parts.push(EVENT_PHRASE[session.last_event_kind]);
  }
  const reason = session.end_reason?.trim();
  if (session.status === 'ended' && reason) parts.push(reason);
  return parts.join(' · ');
}

/**
 * Where a row links to: the session in the Agents screen. Provisional until SHL-2 adds routing;
 * until then following it only changes the URL fragment. Every part is encoded, so an agent's id
 * can never form another URL.
 */
export function sessionHref(key: SessionKey): string {
  return `#/agents/${encodeURIComponent(key.source)}/${encodeURIComponent(key.id)}`;
}

/** Why the sessions could not be shown, in words. */
export function sessionsErrorText(error: SessionsError): string {
  return error.kind === 'unavailable'
    ? 'Nakama could not open its session database.'
    : `Sessions could not be read: ${error.message}`;
}
