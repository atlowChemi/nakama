import { type DisplayStatus, displayStatus } from '@nakama/ui/status/status';

import type {
  AttentionRequest,
  EventKind,
  SessionKey,
  SessionsError,
  SessionSummary,
  Source,
} from '../../bindings';
import { stripInjectedBlocks } from './promptPreview';

/**
 * The Projects section's model (PRD 07 FR-5): sessions grouped by project folder, each project
 * with a status summary. Pure functions, so the screen's components only render.
 *
 * Every string here that comes from a session (title, path, tool name, summary, end reason) is
 * agent output, so it is rendered as text only, never as HTML.
 */

/**
 * Statuses as rows show them, from most to least urgent: the order of rows and summary counts.
 * Unread (an Idle session with a message you have not seen, PRD 07 FR-5a) comes before Idle.
 */
export const STATUS_ORDER: readonly DisplayStatus[] = [
  'needs_you',
  'working',
  'unread',
  'idle',
  'ended',
];

const STATUS_RANK: Readonly<Record<DisplayStatus, number>> = {
  needs_you: 0,
  working: 1,
  unread: 2,
  idle: 3,
  ended: 4,
};

/** How a count reads in a project's summary, as on the design boards: "1 needs you · 2 working". */
const SUMMARY_LABEL: Readonly<Record<DisplayStatus, string>> = {
  needs_you: 'needs you',
  working: 'working',
  unread: 'unread',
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

/**
 * How long an ended session stays on Home after it ended: its row leaves then, nested or not, and a
 * project card leaves with its last session. Home is for what is happening now; the store and the
 * Agents list keep every session.
 */
export const ENDED_ON_HOME_US = 60 * 60 * 1_000_000;

/** Whether `session` has left Home at `nowUs` (epoch microseconds): it ended an hour ago or more. */
export function hasLeftHome(session: SessionSummary, nowUs: number): boolean {
  return session.status === 'ended' && nowUs - session.status_since >= ENDED_ON_HOME_US;
}

/**
 * The latest instant, at or before `nowUs`, at which one of `sessions` left Home; minus infinity
 * when none has. Grouping with it as the time leaves out exactly the sessions that have left by
 * `nowUs`, and it changes only when another one leaves, so Home regroups then and not on every
 * tick of the clock.
 */
export function leftHomeHorizon(sessions: readonly SessionSummary[], nowUs: number): number {
  let horizon = Number.NEGATIVE_INFINITY;
  for (const session of sessions) {
    if (session.status !== 'ended') continue;
    const leaves = session.status_since + ENDED_ON_HOME_US;
    if (leaves <= nowUs && leaves > horizon) horizon = leaves;
  }
  return horizon;
}

/** "2 more ended", for the Ended rows a card leaves out. */
export function hiddenEndedText(count: number): string {
  return `${count} more ended`;
}

/** Counts per status as rows show it: Unread apart from Idle. */
export type StatusCounts = Readonly<Record<DisplayStatus, number>>;

/**
 * A row and the rows nested under it: the sessions it started that are in the same card (PRD 07
 * FR-5c).
 */
export interface SessionNode {
  readonly session: SessionSummary;
  /** Sessions this one started, in the same card, most urgent first. */
  readonly children: readonly SessionNode[];
  /** The parent's title, when this row is nested under it: said by screen readers. */
  readonly parentTitle: string | null;
  /** The parent's title, when the parent is in another card: shown as "Started from …". */
  readonly startedFrom: string | null;
  /**
   * Ended sessions started from this one and left out beyond the {@link MAX_ENDED_ROWS} most
   * recent ended nested rows (each with the ended sessions nested under it): "N more ended".
   */
  readonly hiddenEnded: number;
}

export interface Project {
  /** Identifies the project across updates: its {@link projectKey}, or '' for none. */
  readonly id: string;
  /** The directory's last segment, such as `nakama`. */
  readonly name: string;
  /** The directory as shown, with the home directory written `~`; null when there is none. */
  readonly path: string | null;
  /**
   * The rows it shows, each with the sessions it started nested under it. Top-level rows are
   * ordered by their most urgent session (see {@link compareSessions}), nested rows by their own.
   */
  readonly rows: readonly SessionNode[];
  /** Every row it shows, in display order: each row, then the rows nested under it. */
  readonly sessions: readonly SessionSummary[];
  /**
   * Ended sessions left out beyond the {@link MAX_ENDED_ROWS} most recent ended top-level rows
   * (each with the ended sessions nested under it). Nested rows count theirs per row
   * ({@link SessionNode.hiddenEnded}).
   */
  readonly hiddenEnded: number;
  /** Counts of its sessions on Home, shown or counted in "N more ended". */
  readonly counts: StatusCounts;
  /** The counts as one line, most urgent first, such as "1 needs you · 2 working". */
  readonly summary: string;
  /**
   * Its place among the pinned projects (0 for the first pinned), or null when it is not pinned
   * (PRD 07 FR-5b).
   */
  readonly pin: number | null;
}

/** `/a/b/` and `/a/b` are one directory. The root stays `/`. */
function trimSlashes(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  return trimmed === '' && path.startsWith('/') ? '/' : trimmed;
}

/**
 * The first of `folders` that is not blank, without trailing slashes. Spaces are kept (a folder's
 * name may start or end with one): the same rule the store keys pinned projects by
 * (`store::pins::project_key`), so a pin always matches its card.
 */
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

/** A session key as one string, for lookups. */
function keyId(key: SessionKey): string {
  return `${key.source}:${key.id}`;
}

/** How a session's row shows its status: Unread on an Idle session with an unseen message. */
export function rowStatus(session: SessionSummary): DisplayStatus {
  return displayStatus(session.status, session.unread);
}

/** Orders a card's rows ({@link sessionOrder}). */
export type CompareSessions = (a: SessionSummary, b: SessionSummary) => number;

/**
 * Most urgent status first, Unread before Idle (PRD 07 FR-5a). Within Needs you and Working, the
 * session that has been in it longest comes first (as Needs you cards are oldest first); within
 * Unread, the newest message; within Idle and Ended, the most recent. Ties go by key, so the order
 * is stable. Ordering by status time rather than last activity keeps rows from jumping on every
 * tool call.
 *
 * Sessions in `keptUnread` (by {@link sessionId}) still sort as Unread: rows just read while the
 * user works in Projects stay in place for a while (PRD 07 FR-8).
 */
export function sessionOrder(keptUnread: ReadonlySet<string> = new Set()): CompareSessions {
  const rank = (session: SessionSummary): number =>
    STATUS_RANK[
      session.status === 'idle' && keptUnread.has(keyId(session.key))
        ? 'unread'
        : rowStatus(session)
    ];
  return (a, b) => {
    const byStatus = rank(a) - rank(b);
    if (byStatus !== 0) return byStatus;
    return byTime(a, b, rank(a)) || compareKeys(a.key, b.key);
  };
}

/** Two sessions of one rank, by time: see {@link sessionOrder}. */
function byTime(a: SessionSummary, b: SessionSummary, rank: number): number {
  if (rank <= STATUS_RANK.working) return a.status_since - b.status_since;
  if (rank === STATUS_RANK.unread) {
    return (b.last_message_at ?? b.status_since) - (a.last_message_at ?? a.status_since);
  }
  return b.status_since - a.status_since;
}

/** {@link sessionOrder} with no row kept in place. */
export const compareSessions: CompareSessions = sessionOrder();

/** Counts per status as rows show it, every status present: Unread apart from Idle. */
export function countStatuses(sessions: readonly SessionSummary[]): StatusCounts {
  const counts: Record<DisplayStatus, number> = {
    needs_you: 0,
    working: 0,
    unread: 0,
    idle: 0,
    ended: 0,
  };
  for (const session of sessions) counts[rowStatus(session)] += 1;
  return counts;
}

/** "1 needs you · 2 working": the statuses that have sessions, most urgent first. */
export function summarize(counts: StatusCounts): string {
  return STATUS_ORDER.filter((status) => counts[status] > 0)
    .map((status) => `${counts[status]} ${SUMMARY_LABEL[status]}`)
    .join(' · ');
}

/**
 * Projects in a stable order: pinned projects first, in the order they were pinned (PRD 07
 * FR-5b); then the rest by name, then by path, with the no-directory group last. Status never
 * moves a card, so a card does not jump under the pointer at every turn boundary or permission
 * prompt (PRD 07 FR-8); its rows and summary show that it needs you.
 */
export function compareProjects(a: Project, b: Project): number {
  if (a.pin !== null || b.pin !== null) {
    if (a.pin === null) return 1;
    if (b.pin === null) return -1;
    return a.pin - b.pin;
  }
  if ((a.id === '') !== (b.id === '')) return a.id === '' ? 1 : -1;
  return (
    a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }) ||
    a.id.localeCompare(b.id)
  );
}

export interface GroupOptions {
  /** The home directory, written `~` in paths; null shows paths in full. */
  readonly home?: string | null;
  /**
   * The current time in epoch microseconds, to leave out sessions that ended an hour ago or more
   * ({@link hasLeftHome}). Without it no session is left out.
   */
  readonly nowUs?: number;
  /**
   * The pinned projects, by {@link projectKey}, the first pinned first (PRD 07 FR-5b). A pinned
   * project keeps its card when it has no session on Home, even none at all.
   */
  readonly pins?: readonly string[];
  /**
   * Sessions that still sort as Unread though they were just read, by {@link sessionId}: kept in
   * place while the user works in Projects (PRD 07 FR-8).
   */
  readonly keptUnread?: ReadonlySet<string>;
}

/** The session in `node`'s tree that sorts first by `compare`: its most urgent. */
function leadOf(node: SessionNode, compare: CompareSessions): SessionSummary {
  let lead = node.session;
  for (const child of node.children) {
    const childLead = leadOf(child, compare);
    if (compare(childLead, lead) < 0) lead = childLead;
  }
  return lead;
}

function flatten(node: SessionNode, into: SessionSummary[]): SessionSummary[] {
  into.push(node.session);
  for (const child of node.children) flatten(child, into);
  return into;
}

/**
 * One card's rows as trees: a session nests under the session that started it when both are in
 * the card. A session whose parent is in another card is a top-level row that names it. Trees are
 * ordered by their most urgent session, so a child that needs you is never buried under an ended
 * parent.
 */
function nest(
  members: readonly SessionSummary[],
  all: ReadonlyMap<string, SessionSummary>,
  compare: CompareSessions,
): SessionNode[] {
  const compareTrees = treeOrder(compare);
  const inCard = new Set(members.map((member) => keyId(member.key)));
  const childrenOf = new Map<string, SessionSummary[]>();
  const tops: SessionSummary[] = [];
  for (const member of members) {
    const parent = member.parent && keyId(member.parent);
    if (parent && parent !== keyId(member.key) && inCard.has(parent)) {
      const siblings = childrenOf.get(parent);
      if (siblings) siblings.push(member);
      else childrenOf.set(parent, [member]);
    } else {
      tops.push(member);
    }
  }

  const placed = new Set<string>();
  const build = (session: SessionSummary, parentTitle: string | null): SessionNode => {
    const id = keyId(session.key);
    placed.add(id);
    const title = sessionTitle(session);
    const built: SessionNode[] = [];
    for (const child of (childrenOf.get(id) ?? []).toSorted(compare)) {
      if (!placed.has(keyId(child.key))) built.push(build(child, title));
    }
    const { shown, hidden } = capEnded(built.toSorted(compareTrees));
    const parent = parentTitle === null && session.parent ? all.get(keyId(session.parent)) : null;
    return {
      session,
      children: shown,
      parentTitle,
      startedFrom: parent && !inCard.has(keyId(parent.key)) ? sessionTitle(parent) : null,
      hiddenEnded: hidden,
    };
  };

  const trees = tops.toSorted(compare).map((top) => build(top, null));
  // Sessions whose parents start each other (a cycle) are not reached from a top-level row.
  for (const member of members.toSorted(compare)) {
    if (!placed.has(keyId(member.key))) trees.push(build(member, null));
  }
  return trees.toSorted(compareTrees);
}

/** Trees by their most urgent session, then by their top session's key. */
function treeOrder(compare: CompareSessions): (a: SessionNode, b: SessionNode) => number {
  return (a, b) =>
    compare(leadOf(a, compare), leadOf(b, compare)) || compareKeys(a.session.key, b.session.key);
}

/** The ended sessions a tree's rows already leave out, at every depth. */
function hiddenWithin(node: SessionNode): number {
  return node.children.reduce((sum, child) => sum + hiddenWithin(child), node.hiddenEnded);
}

/**
 * Keeps every tree with a session that has not ended and the {@link MAX_ENDED_ROWS} first trees
 * whose sessions have all ended; counts every session of the trees left out, including those
 * their own rows had already left out.
 */
function capEnded(trees: readonly SessionNode[]): { shown: SessionNode[]; hidden: number } {
  const shown: SessionNode[] = [];
  let endedTrees = 0;
  let hidden = 0;
  for (const tree of trees) {
    const sessions = flatten(tree, []);
    if (sessions.every((session) => session.status === 'ended')) {
      endedTrees += 1;
      if (endedTrees > MAX_ENDED_ROWS) {
        hidden += sessions.length + hiddenWithin(tree);
        continue;
      }
    }
    shown.push(tree);
  }
  return { shown, hidden };
}

/**
 * Groups sessions into projects by {@link projectKey}. Sessions without one form one group. In a
 * project, sessions nest under the session that started them ({@link SessionNode}); rows are
 * ordered by {@link compareSessions}, projects by {@link compareProjects}.
 *
 * Ended sessions pile up (every `/clear` ends one), so a session leaves Home
 * {@link ENDED_ON_HOME_US} after it ended, top-level or nested, and a project leaves with its last
 * session; of those still inside the hour, a card or row shows its {@link MAX_ENDED_ROWS} most
 * recent Ended rows and counts the rest. A session whose parent has left Home names it ("Started
 * from …").
 */
export function groupProjects(
  sessions: readonly SessionSummary[],
  {
    home = null,
    nowUs = Number.NEGATIVE_INFINITY,
    pins = [],
    keptUnread = new Set<string>(),
  }: GroupOptions = {},
): Project[] {
  const compare = keptUnread.size === 0 ? compareSessions : sessionOrder(keptUnread);
  const groups = new Map<string, SessionSummary[]>();
  const all = new Map<string, SessionSummary>();
  // Every session of each project, those that have left Home included: a pinned project with
  // none on Home still shows its path as they wrote it.
  const everyByKey = new Map<string, SessionSummary[]>();
  const pinOrder = pinIndex(pins);
  for (const session of sessions) {
    all.set(keyId(session.key), session);
    const key = projectKey(session) ?? '';
    if (pinOrder.has(key)) {
      const every = everyByKey.get(key);
      if (every) every.push(session);
      else everyByKey.set(key, [session]);
    }
    if (hasLeftHome(session, nowUs)) continue;
    const group = groups.get(key);
    if (group) group.push(session);
    else groups.set(key, [session]);
  }

  const projects: Project[] = [];
  for (const [key, members] of groups) {
    const counts = countStatuses(members);
    // A tree is ended when every session in it is; those beyond the most recent few are counted.
    const { shown: rows, hidden: hiddenEnded } = capEnded(nest(members, all, compare));
    const path = key === '' ? null : cardPath(members, home);
    projects.push({
      id: key,
      name: projectName(path),
      path: path === null ? null : displayPath(path, home),
      rows,
      sessions: rows.flatMap((row) => flatten(row, [])),
      hiddenEnded,
      counts,
      summary: summarize(counts),
      pin: pinOrder.get(key) ?? null,
    });
  }

  // Pinned projects with no session on Home keep their card, empty.
  for (const [key, pin] of pinOrder) {
    if (groups.has(key)) continue;
    const path = cardPath(everyByKey.get(key) ?? [], home) ?? key;
    projects.push({
      id: key,
      name: projectName(path),
      path: displayPath(path, home),
      rows: [],
      sessions: [],
      hiddenEnded: 0,
      counts: countStatuses([]),
      summary: '',
      pin,
    });
  }

  return projects.toSorted(compareProjects);
}

/**
 * Each pinned project's place in the pin order, by key. Blank keys (the no-directory group) and
 * repeats are passed over, so the places run 0, 1, 2, … in pin order.
 */
function pinIndex(pins: readonly string[]): Map<string, number> {
  const order = new Map<string, number>();
  for (const pin of pins) {
    const key = firstFolder([pin]);
    if (key !== null && !order.has(key)) order.set(key, order.size);
  }
  return order;
}

/** What a pinned card with no session on Home says. */
export const NO_SESSIONS_ON_HOME = 'No recent sessions';

/** The pin button's label: what it does to the project. */
export function pinLabel(project: Pick<Project, 'name' | 'pin'>): string {
  return `${project.pin === null ? 'Pin' : 'Unpin'} ${project.name}`;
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

/** What a session's tool tag shows: the tool that reports it, when that is not Claude Code. */
export interface ToolLabel {
  /** The tool's name: an agent's own, "Background job" or "Unknown tool". */
  readonly name: string;
  /** More about it, for the tag's tooltip: which process reported an unknown tool. */
  readonly description: string | null;
}

/** The tag of a tool Nakama did not recognize. */
export const UNKNOWN_TOOL = 'Unknown tool';

/** Each integration's name, for a session whose tool is not known yet. */
const SOURCE_NAME: Readonly<Record<Source, string>> = {
  'claude-code': 'Claude Code',
  opencode: 'OpenCode',
};

/**
 * The tool tag of a session (PRD 07 FR-5a, PRD 03 FR-18a): null for Claude Code, the usual case;
 * else the agent's name, "Background job" for a Claude Code job, or "Unknown tool" with the
 * process that ran the hook. While the tool is not known, the integration the session reports
 * through stands in: none for Claude Code's hooks, its name for any other (such as OpenCode), so
 * nothing that is not Claude Code goes untagged. Names are agent output: text only.
 */
export function toolLabel(session: Pick<SessionSummary, 'tool' | 'key'>): ToolLabel | null {
  const { tool } = session;
  if (tool === null) {
    const { source } = session.key;
    return source === 'claude-code' ? null : { name: SOURCE_NAME[source], description: null };
  }
  if (tool.kind === 'claude_code') return null;
  if (tool.kind === 'claude_code_background_job') {
    return { name: 'Background job', description: null };
  }
  if (tool.kind === 'other_agent') {
    return { name: tool.name.trim() || UNKNOWN_TOOL, description: null };
  }
  const process = tool.process_name?.trim();
  return {
    name: UNKNOWN_TOOL,
    description: process
      ? `Reported by an unrecognized process named ${process}. Not Claude Code.`
      : 'Reported by a process Nakama did not recognize. Not Claude Code.',
  };
}

/**
 * The row's title: the session's title, else the start of the latest prompt, else "Untitled
 * session". The backend resolves the title (PRD 07 FR-5d): the custom title (Claude Code's
 * `--name`, `/rename`), else Claude Desktop's title for the session, else the title the session
 * that started it gave it. A terminal session nobody named has none and shows its latest prompt;
 * one first seen mid-turn (connected while it ran) has no prompt either until its next one.
 */
export function sessionTitle(session: SessionSummary): string {
  // A blank title or prompt counts as none.
  const title = session.title?.trim();
  if (title) return title;
  // Blocks an app injected ahead of the prompt are not the user's words.
  const prompt = stripInjectedBlocks(session.last_prompt_preview ?? '');
  if (prompt) return prompt;
  return UNTITLED;
}

function attentionPhrase(request: AttentionRequest): string {
  if (request.type === 'question') return 'asked a question';
  if (request.type === 'held_message') return 'holds a message for approval';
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
 * `attention`: connected, but Nakama's entries are out of date and the launch check did not repair
 * them on its own (INS-4); a Connect review shows the fix. `quiet`: connected and current, but
 * Claude Code's new sessions send nothing (Q40, INS-9); the fix is in Claude Code's settings.
 */
export type ConnectionState = 'unknown' | 'connected' | 'attention' | 'quiet' | 'none';

/** What Home says while the connection needs attention. */
export const ATTENTION = {
  title: 'Claude Code needs attention',
  hint: 'Nakama’s hooks are out of date, and Nakama did not repair them on its own. Review the change to fix them.',
  action: 'Review connection',
} as const;

/**
 * What Home says while a connected Claude Code may not be reporting (Q40). It names no cause: the
 * process table cannot tell every silent `claude` from a session. Nothing in Nakama fixes it;
 * Claude Code's `/doctor` shows settings errors.
 */
export const NOT_REPORTING = {
  title: 'Claude Code may not be reporting',
  hint: 'Claude Code is running, but Nakama has heard nothing from its new sessions for a few minutes. If they should be reporting, Claude Code may be ignoring its hooks: an invalid value in its settings, or disableAllHooks in a project’s .claude/settings.json or .claude/settings.local.json, turns them off. Run /doctor in Claude Code to check.',
} as const;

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
  // ProjectsSection adds a button to Connect here; onboarding (INS-6) takes it over.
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
      hint: 'Sessions leave Home an hour after they end. New Claude Code sessions show up here as soon as they start.',
      note: null,
    };
  }
  return {
    title: 'No sessions yet',
    hint: 'Claude Code sessions, from the terminal or Claude Desktop, show up here under their project as soon as they start.',
    note: connection === 'unknown' ? 'They appear once Claude Code is connected to Nakama.' : null,
  };
}

/** "Started from Fix login bug": the line on a row whose parent is in another card. */
export function startedFromText(parentTitle: string): string {
  return `Started from ${parentTitle}`;
}

/** What screen readers say for the rows nested under a row. */
export function childrenLabel(parentTitle: string): string {
  return `Sessions started from ${parentTitle}`;
}

/** Why the sessions could not be shown, in words. */
export function sessionsErrorText(error: SessionsError): string {
  return error.kind === 'unavailable'
    ? 'Nakama could not open its session database.'
    : `Sessions could not be read: ${error.message}`;
}
