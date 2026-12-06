import { commandLanguage } from '@nakama/ui/markdown/highlight';

import type {
  Attention,
  AttentionOption,
  QuestionOrigin,
  SessionKey,
  SessionSummary,
} from '../../bindings';
import {
  displayPath,
  projectName,
  projectPath,
  sessionHref,
  sessionTitle,
  type ToolLabel,
  toolLabel,
} from './projects';

/**
 * The Needs you section's model (PRD 07 FR-3): one card per wait, oldest first. Pure functions, so
 * the components only render. Every string from a session (title, tool, command, question,
 * options) is agent output: render it as text only, never as HTML.
 */

/** What a card asks for, as its label says. */
export type NeedKind = 'permission' | 'question' | 'held_message';

export const KIND_LABEL: Readonly<Record<NeedKind, string>> = {
  permission: 'Permission',
  question: 'Question',
  held_message: 'Held message',
};

/**
 * What a held message's card says (spec question Q86, PRD 09 FR-16): the session holds a message
 * from another session until the user approves it there. Nakama cannot approve it, so the card
 * has no Allow or Deny.
 */
export const HELD_MESSAGE_ASK = 'A message from another session needs your approval in the session';

/** The buttons of a permission card. */
export const PERMISSION_ACTIONS = ['Allow once', 'Deny'] as const;

/** The link on every card. */
export const OPEN_CONVERSATION = 'Open conversation';

interface NeedBase {
  /**
   * Identifies the card across updates: the session and which of its agents waits. A held message
   * also carries when it began, since it sits beside the agent's other waits and several can be
   * held at once (Q86).
   */
  readonly id: string;
  readonly key: SessionKey;
  /** When the wait began, in epoch microseconds. */
  readonly sinceUs: number;
  /** The project's name, as its card in Projects shows it. */
  readonly project: string;
  /** The project folder as shown (`~/…`); null when the session reported none. */
  readonly projectPath: string | null;
  /** The tool that reports the session, when it is not Claude Code (PRD 07 FR-5a). */
  readonly tool: ToolLabel | null;
  /** The app that launched the session, such as `Terminal`; null when it is not known. */
  readonly launcher: string | null;
  /** The session's title, as its row in Projects shows it. */
  readonly title: string;
  /** Whether one of the session's sub-agents waits, rather than its main agent. */
  readonly subAgent: boolean;
  /** The sub-agent that waits; null for the main agent. */
  readonly agentId: string | null;
  /** Where "Open conversation" goes: the session in the Agents screen. */
  readonly href: string;
}

export interface PermissionNeed extends NeedBase {
  readonly kind: 'permission';
  /** "Wants to run Bash", or "Wants permission" when the tool is not known. */
  readonly ask: string;
  /** The call's one-line summary, such as the Bash command, in full; null when there is none. */
  readonly summary: string | null;
  /** The summary's language when it is code (`bash` for a Bash command), to highlight it. */
  readonly lang: string | null;
  /** The agent's own words about the prompt, shown only when there is no summary. */
  readonly message: string | null;
}

export interface QuestionNeed extends NeedBase {
  readonly kind: 'question';
  /** The question, in full. */
  readonly question: string;
  /** The agent's own options, in its order; may be empty (a free-text answer). */
  readonly options: readonly AttentionOption[];
  /** Whether more than one option may be chosen. */
  readonly multiSelect: boolean;
  /** The MCP server whose form asks, for a question from one. */
  readonly mcpServer: string | null;
  /** Where the question came from: only an end-of-turn question is answered by a message. */
  readonly origin: QuestionOrigin;
  /** Whether the session's process runs, as far as Nakama follows it (RPL-5). */
  readonly live: boolean;
  /** Whether the session skips permission prompts, so it would hold a message (Q85). */
  readonly skipsPrompts: boolean;
}

/** A message from another session, held until the user approves it in the session (Q86). */
export interface HeldMessageNeed extends NeedBase {
  readonly kind: 'held_message';
}

export type Need = PermissionNeed | QuestionNeed | HeldMessageNeed;

/** The permission mode of a session that skips permission prompts, as Claude Code names it. */
const BYPASS_PERMISSIONS = 'bypassPermissions';

/** Blank reads as none. */
function text(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed === undefined || trimmed === '' ? null : trimmed;
}

/** "Wants to run Bash"; "Wants permission" when the tool is not known. */
export function permissionAsk(toolName: string | null | undefined): string {
  const tool = text(toolName);
  return tool ? `Wants to run ${tool}` : 'Wants permission';
}

/**
 * The waits a session needs you for: every one, oldest first, while its status is Needs you; none
 * otherwise. An older backend sends only the oldest (`attention`).
 */
export function waitsOf(session: SessionSummary): readonly Attention[] {
  if (session.status !== 'needs_you') return [];
  if (session.attentions.length > 0) return session.attentions;
  return session.attention ? [session.attention] : [];
}

function keyId(key: SessionKey): string {
  return `${key.source}:${key.id}`;
}

/**
 * A wait's card id: the session and its agent. A held message waits beside that agent's prompts
 * rather than in their place, so its id adds when it began.
 */
export function needId(key: SessionKey, wait: Attention): string {
  const agent = `${keyId(key)}#${wait.agent_id ?? ''}`;
  return wait.request.type === 'held_message' ? `${agent}#held@${wait.since}` : agent;
}

/** One card for one wait of `session`. */
export function needOf(session: SessionSummary, wait: Attention, home: string | null): Need {
  const path = projectPath(session);
  const base: NeedBase = {
    id: needId(session.key, wait),
    key: session.key,
    sinceUs: wait.since,
    project: projectName(path),
    projectPath: path === null ? null : displayPath(path, home),
    tool: toolLabel(session),
    launcher: text(session.launcher?.name),
    title: sessionTitle(session),
    subAgent: wait.agent_id !== null,
    agentId: wait.agent_id,
    href: sessionHref(session.key),
  };
  const { request } = wait;
  if (request.type === 'held_message') return { ...base, kind: 'held_message' };
  if (request.type === 'permission') {
    const summary = text(request.summary);
    return {
      ...base,
      kind: 'permission',
      ask: permissionAsk(request.tool_name),
      summary,
      lang: summary === null ? null : commandLanguage(request.tool_name),
      message: summary === null ? text(request.message) : null,
    };
  }
  return {
    ...base,
    kind: 'question',
    question: text(request.question) ?? 'The agent asked a question.',
    options: (request.options ?? []).filter((option) => text(option.label) !== null),
    multiSelect: request.multi_select ?? false,
    mcpServer: request.origin === 'mcp_elicitation' ? text(wait.mcp_server) : null,
    origin: request.origin,
    live: session.process?.liveness === 'running',
    skipsPrompts: session.permission_mode === BYPASS_PERMISSIONS,
  };
}

/**
 * Oldest wait first. Ties go by session, then the main agent before its sub-agents, then by
 * sub-agent id, so the order is stable.
 */
export function compareNeeds(a: Need, b: Need): number {
  return a.sinceUs - b.sinceUs || a.id.localeCompare(b.id);
}

export interface NeedsOptions {
  /** The home directory, written `~` in paths; null shows paths in full. */
  readonly home?: string | null;
}

/**
 * Every card Home's Needs you section shows (PRD 07 FR-3): one per wait of every session that
 * needs you (a session's main agent and each of its sub-agents wait apart, and each is answered
 * apart), oldest first.
 */
export function needsOf(
  sessions: readonly SessionSummary[],
  { home = null }: NeedsOptions = {},
): Need[] {
  return sessions
    .flatMap((session) => waitsOf(session).map((wait) => needOf(session, wait, home)))
    .toSorted(compareNeeds);
}

/** "Pick one or more", under a question that takes several options. */
export const MULTI_SELECT_HINT = 'Pick one or more';

/** The line naming an MCP server's form. */
export function mcpFormText(server: string): string {
  return `Form from ${server}`;
}

/** What screen readers say for a card's sub-agent tag. */
export const SUB_AGENT = 'Sub-agent';

/** What the section says when nothing waits on you (PRD 07 FR-7). */
export const NOTHING_NEEDS_YOU = {
  title: 'Nothing needs you',
  hint: 'Permissions and questions from your sessions show up here, oldest first.',
} as const;

/** A card as shown: its wait, and whether it was answered while the hold kept it in place. */
export interface NeedItem {
  readonly need: Need;
  readonly answered: boolean;
}

/**
 * What the section shows next, from what it `shown` and the `live` waits (oldest first). Without
 * a hold, exactly the live waits. While `held` (the user points at or works in the section), no
 * card moves: every shown card keeps its place, updated when its wait is still live and marked
 * answered when it is not, and new waits join at the end.
 */
export function holdNeeds(
  shown: readonly NeedItem[],
  live: readonly Need[],
  held: boolean,
): NeedItem[] {
  if (!held) return live.map((need) => ({ need, answered: false }));
  const byId = new Map(live.map((need) => [need.id, need]));
  const kept = shown.map((item) => {
    const current = byId.get(item.need.id);
    return current ? { need: current, answered: false } : { need: item.need, answered: true };
  });
  const shownIds = new Set(shown.map((item) => item.need.id));
  const added = live
    .filter((need) => !shownIds.has(need.id))
    .map((need) => ({ need, answered: false }));
  return [...kept, ...added];
}

/** What an answered card says while it stays in place. */
/** What an answered card shows in place of its wait time. */
export const ANSWERED_LABEL = 'Answered';

export const ANSWERED = 'Answered. This card leaves once the pointer or focus leaves Needs you.';
