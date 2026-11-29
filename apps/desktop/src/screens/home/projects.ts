import type {
  AttentionRequest,
  EventKind,
  SessionKey,
  SessionsError,
  SessionStatus,
  SessionSummary,
} from '../../bindings';

/**
 * The Projects section's model (PRD 07 FR-5): sessions grouped by project folder, each project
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

/** The name of the group for sessions that reported no project folder. */
export const NO_DIRECTORY_NAME = 'No project folder';

const UNTITLED = 'Untitled session';

/** How many Ended rows a project card shows, most recent first; the rest are counted. */
export const MAX_ENDED_ROWS = 3;

/** A project whose sessions have all ended leaves Home this long after the last one ended. */
export const ENDED_PROJECT_TTL_US = 24 * 60 * 60 * 1_000_000;

/** "2 more ended", for the Ended rows a card leaves out. */
export function hiddenEndedText(count: number): string {
  return `${count} more ended`;
}

export type StatusCounts = Readonly<Record<SessionStatus, number>>;

export interface Project {
  /** Identifies the project across updates: its {@link projectKey}, or '' for none. */
  readonly id: string;
  /** The directory's last segment, such as `nakama`. */
  readonly name: string;
  /** The directory as shown, with the home directory written `~`; null when there is none. */
  readonly path: string | null;
  /** The rows it shows, most urgent first (see {@link compareSessions}). */
  readonly sessions: readonly SessionSummary[];
  /** Ended sessions left out of `sessions` beyond the {@link MAX_ENDED_ROWS} most recent. */
  readonly hiddenEnded: number;
  /** Counts of every session, shown or not. */
  readonly counts: StatusCounts;
  /** The counts as one line, most urgent first, such as "1 needs you · 2 working". */
  readonly summary: string;
}

/** `/a/b/` and `/a/b` are one directory. The root stays `/`. */
function trimSlashes(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  return trimmed === '' && path.startsWith('/') ? '/' : trimmed;
}

/** The first of `folders` that is not blank, without trailing slashes. */
function firstFolder(folders: readonly (string | null | undefined)[]): string | null {
  for (const folder of folders) {
    if (folder?.trim()) return trimSlashes(folder);
  }
  return null;
}

/**
 * The folder a session was started in: its project folder, else the working directory it started
 * in (older helpers and agents that report no project folder). Never the latest working
 * directory, which follows the shell's `cd`. Blank reads as none.
 */
export function projectFolder(session: SessionSummary): string | null {
  return firstFolder([session.project_dir, session.start_cwd]);
}

/**
 * What a session is grouped by: the key the backend resolved for its project folder (its
 * repository's main worktree when it is a linked git worktree, with symlinks resolved), else,
 * until the backend has looked, the folder itself. A session that changes folder stays in its
 * card, and all worktrees of a repository share one.
 */
export function projectKey(session: SessionSummary): string | null {
  return firstFolder([session.project?.key, projectFolder(session)]);
}

/** The folder shown for a session's project: as written, not with symlinks resolved. */
export function projectPath(session: SessionSummary): string | null {
  return firstFolder([session.project?.path, projectFolder(session)]);
}

/**
 * The path a card shows when its sessions name the same folder in different ways (through a
 * symlink, or as git names a worktree's main worktree): the shortest as displayed, then the first
 * alphabetically, so it does not change with the order sessions arrive in.
 */
function cardPath(members: readonly SessionSummary[], home: string | null): string | null {
  let best: { path: string; shown: string } | null = null;
  for (const member of members) {
    const path = projectPath(member);
    if (path === null) continue;
    const shown = displayPath(path, home);
    if (
      best === null ||
      shown.length < best.shown.length ||
      (shown.length === best.shown.length && shown < best.shown)
    ) {
      best = { path, shown };
    }
  }
  return best?.path ?? null;
}

/** A directory's last segment, which names the project. */
export function projectName(folder: string | null): string {
  if (folder === null || folder.trim() === '') return NO_DIRECTORY_NAME;
  const path = trimSlashes(folder);
  if (path === '/') return '/';
  return path.slice(path.lastIndexOf('/') + 1) || path;
}

/** A directory as shown: inside the home directory it starts with `~`, as on the boards. */
export function displayPath(folder: string, home: string | null): string {
  const path = trimSlashes(folder);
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
 * Projects in a stable order: by name, then by path, with the no-directory group last. Status
 * never moves a card, so a card does not jump under the pointer at every turn boundary or
 * permission prompt (PRD 07 FR-8); its rows and summary show that it needs you.
 */
export function compareProjects(a: Project, b: Project): number {
  if ((a.id === '') !== (b.id === '')) return a.id === '' ? 1 : -1;
  return (
    a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }) ||
    a.id.localeCompare(b.id)
  );
}

export interface GroupOptions {
  /** The home directory, written `~` in paths; null shows paths in full. */
  readonly home?: string | null;
  /** The current time in epoch microseconds, to drop projects that ended long ago. */
  readonly nowUs?: number;
}

/**
 * Groups sessions into projects by {@link projectKey}. Sessions without one form one group. Rows in a project are ordered by {@link compareSessions}, projects by
 * {@link compareProjects}.
 *
 * Ended sessions pile up (every `/clear` ends one), so a card shows only its
 * {@link MAX_ENDED_ROWS} most recent Ended rows and counts the rest, and a project whose sessions
 * have all ended is left out once the last one ended more than {@link ENDED_PROJECT_TTL_US} ago.
 */
export function groupProjects(
  sessions: readonly SessionSummary[],
  { home = null, nowUs = Number.POSITIVE_INFINITY }: GroupOptions = {},
): Project[] {
  const groups = new Map<string, SessionSummary[]>();
  for (const session of sessions) {
    const key = projectKey(session) ?? '';
    const group = groups.get(key);
    if (group) group.push(session);
    else groups.set(key, [session]);
  }

  const projects: Project[] = [];
  for (const [key, members] of groups) {
    const sorted = members.toSorted(compareSessions);
    const counts = countStatuses(sorted);
    if (counts.ended === sorted.length) {
      // Sorted most recent first, so the first row ended last.
      const lastEnded = sorted[0]?.status_since ?? 0;
      if (Number.isFinite(nowUs) && nowUs - lastEnded > ENDED_PROJECT_TTL_US) continue;
    }
    const live = sorted.length - counts.ended;
    const shown = sorted.slice(0, live + MAX_ENDED_ROWS);
    const path = key === '' ? null : cardPath(sorted, home);
    projects.push({
      id: key,
      name: projectName(path),
      path: path === null ? null : displayPath(path, home),
      sessions: shown,
      hiddenEnded: sorted.length - shown.length,
      counts,
      summary: summarize(counts),
    });
  }

  return projects.toSorted(compareProjects);
}

/** What tells a row's worktree apart within its repository's card. */
export interface WorktreeLabel {
  /** Shown on the row: the branch, else the worktree folder's name (a detached `HEAD`). */
  readonly text: string;
  /** Said by screen readers, and shown on hover: the worktree's name and branch. */
  readonly description: string;
}

/**
 * The label of a session in a linked worktree, or null for one in the main worktree or a plain
 * folder. Git checks a branch out in one worktree at a time, so the branch tells them apart.
 */
export function worktreeLabel(session: SessionSummary): WorktreeLabel | null {
  const worktree = session.project?.worktree;
  if (!worktree) return null;
  const branch = worktree.branch?.trim();
  const name = worktree.name.trim();
  // A blank branch counts as none.
  if (branch) return { text: branch, description: `Worktree ${name}, branch ${branch}` };
  return { text: name, description: `Worktree ${name}` };
}

/**
 * The row's title: the agent's title, else the start of the latest prompt, else "Untitled
 * session". Claude Code sends a title (`session_title`) only for a session someone named
 * (`--name`, `/rename`), never the title it generates, so most rows show their latest prompt. A
 * session first seen mid-turn (connected while it ran) has neither until its next prompt.
 */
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

/**
 * Whether an agent integration is connected to Nakama, from the installer's status. Unknown until
 * the backend answers (or when it cannot check); Home then says so instead of promising sessions.
 */
export type ConnectionState = 'unknown' | 'connected' | 'none';

export interface EmptyState {
  readonly title: string;
  readonly hint: string;
  /** A second, quieter line, when one is needed. */
  readonly note: string | null;
}

/**
 * What the Projects section says when it has no card to show (PRD 07 FR-7). Sessions are Claude
 * Code's wherever they run (terminal, IDE, Claude Desktop), so the copy names no launcher.
 */
export function emptyState(hasSessions: boolean, connection: ConnectionState): EmptyState {
  // ProjectsSection adds a Connect button here (INS-3); HOM-4 points it at onboarding instead.
  if (connection === 'none') {
    return {
      title: 'Nothing connected',
      hint: 'Connect Claude Code to Nakama and its sessions show up here, under their project.',
      note: null,
    };
  }
  if (hasSessions) {
    return {
      title: 'No recent sessions',
      hint: 'Projects leave Home a day after their last session ended. New Claude Code sessions show up here as soon as they start.',
      note: null,
    };
  }
  return {
    title: 'No sessions yet',
    hint: 'Claude Code sessions, from the terminal or Claude Desktop, show up here under their project as soon as they start.',
    note: connection === 'unknown' ? 'They appear once Claude Code is connected to Nakama.' : null,
  };
}

/** Why the sessions could not be shown, in words. */
export function sessionsErrorText(error: SessionsError): string {
  return error.kind === 'unavailable'
    ? 'Nakama could not open its session database.'
    : `Sessions could not be read: ${error.message}`;
}
