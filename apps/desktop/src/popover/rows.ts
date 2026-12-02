import type { Attention, ReportingTool, SessionKey, SessionSummary } from '../bindings';
import { projectName, projectPath, sessionHref, sessionTitle } from '../screens/home/projects';
import { homeSummary } from '../screens/home/summary';

/**
 * The menu bar popover's model (PRD 06 FR-5, the SHL-D1 board): one row per wait, oldest first,
 * so a new ask joins at the bottom and nothing above it moves under the pointer. Pure functions,
 * so the components only render. Every string from a session (title, tool, command, question,
 * options) is agent output: render it as text only, never as HTML.
 */

export type RowKind = 'permission' | 'question';

export const KIND_LABEL: Readonly<Record<RowKind, string>> = {
  permission: 'Permission',
  question: 'Question',
};

/** A permission row's buttons (Q18: "Allow once"). */
export const PERMISSION_ACTIONS = ['Allow once', 'Deny'] as const;

/** The most options a question shows as buttons of its own; more get one "Choose in Nakama". */
export const MAX_INLINE_OPTIONS = 3;

/** A session's tool, labelled only when it is not Claude Code (SHL-D2). */
export interface ToolLabel {
  readonly text: string;
  /** More about it, in the label's tooltip: the process behind an unknown tool. */
  readonly description: string | null;
}

/**
 * How a question is answered from the row:
 * - `inline`: its options as buttons, when the row has room for them on one line; otherwise one
 *   button with `fallback`, which opens the question in Nakama;
 * - `choose`: one button that opens the question in Nakama (several may be chosen, or there are
 *   more than {@link MAX_INLINE_OPTIONS});
 * - `none`: no options (a free-text answer): only Open.
 */
export type Answers =
  | { readonly mode: 'inline'; readonly options: readonly string[]; readonly fallback: string }
  | { readonly mode: 'choose'; readonly label: string }
  | { readonly mode: 'none' };

interface RowBase {
  /** Identifies the row across updates: the session and which of its agents waits. */
  readonly id: string;
  readonly key: SessionKey;
  /** When the wait began, in epoch microseconds. */
  readonly sinceUs: number;
  /** The project's name. */
  readonly project: string;
  /** The tool that reports the session, when it is not Claude Code. */
  readonly tool: ToolLabel | null;
  /** The app that launched the session, such as `Terminal`; null when it is not known. */
  readonly launcher: string | null;
  readonly title: string;
  /** The session's conversation, where Open goes. */
  readonly href: string;
}

export interface PermissionRow extends RowBase {
  readonly kind: 'permission';
  /** "Wants to run Bash", or "Wants permission" when the tool is not known. */
  readonly ask: string;
  /** The call's one-line summary, such as the Bash command; null when there is none. */
  readonly summary: string | null;
  /** The agent's own words about the prompt, shown only when there is no summary. */
  readonly message: string | null;
}

export interface QuestionRow extends RowBase {
  readonly kind: 'question';
  /** The question, in full; the row cuts it to two lines. */
  readonly question: string;
  readonly answers: Answers;
}

export type PopoverRow = PermissionRow | QuestionRow;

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

/** The label of a session's tool (SHL-D2): none for Claude Code itself. */
export function toolLabel(tool: ReportingTool | null): ToolLabel | null {
  if (tool === null || tool.kind === 'claude_code') return null;
  if (tool.kind === 'claude_code_background_job') {
    return { text: 'Background job', description: null };
  }
  if (tool.kind === 'other_agent') {
    return { text: text(tool.name) ?? 'Unknown tool', description: null };
  }
  const process = text(tool.process_name);
  return { text: 'Unknown tool', description: process ? `Reported by ${process}` : null };
}

/** The one button that opens a question in Nakama, for `count` options. */
export function chooseLabel(count: number, multiSelect: boolean): string {
  return multiSelect ? 'Choose several · Open in Nakama' : `${count} options · Choose in Nakama`;
}

/** How a question with these options is answered from its row (see {@link Answers}). */
export function answersOf(options: readonly string[], multiSelect: boolean): Answers {
  if (options.length === 0) return { mode: 'none' };
  if (multiSelect || options.length > MAX_INLINE_OPTIONS) {
    return { mode: 'choose', label: chooseLabel(options.length, multiSelect) };
  }
  return { mode: 'inline', options, fallback: chooseLabel(options.length, false) };
}

/**
 * The waits a session needs you for: every one, while its status is Needs you; none otherwise. An
 * older backend sends only the oldest (`attention`).
 */
export function waitsOf(session: SessionSummary): readonly Attention[] {
  if (session.status !== 'needs_you') return [];
  if (session.attentions.length > 0) return session.attentions;
  return session.attention ? [session.attention] : [];
}

/** One row for one wait of `session`. */
export function rowOf(session: SessionSummary, wait: Attention): PopoverRow {
  const base: RowBase = {
    id: `${session.key.source}:${session.key.id}#${wait.agent_id ?? ''}`,
    key: session.key,
    sinceUs: wait.since,
    project: projectName(projectPath(session)),
    tool: toolLabel(session.tool),
    launcher: text(session.launcher?.name),
    title: sessionTitle(session),
    href: sessionHref(session.key),
  };
  const { request } = wait;
  if (request.type === 'permission') {
    const summary = text(request.summary);
    return {
      ...base,
      kind: 'permission',
      ask: permissionAsk(request.tool_name),
      summary,
      message: summary === null ? text(request.message) : null,
    };
  }
  const options = (request.options ?? []).flatMap((option) => text(option.label) ?? []);
  return {
    ...base,
    kind: 'question',
    question: text(request.question) ?? 'The agent asked a question.',
    answers: answersOf(options, request.multi_select ?? false),
  };
}

/** Oldest wait first; ties by session, then the main agent before its sub-agents. */
export function compareRows(a: PopoverRow, b: PopoverRow): number {
  return a.sinceUs - b.sinceUs || a.id.localeCompare(b.id);
}

/** Every row the popover shows: one per wait of every session that needs you, oldest first. */
export function popoverRows(sessions: readonly SessionSummary[]): PopoverRow[] {
  return sessions
    .flatMap((session) => waitsOf(session).map((wait) => rowOf(session, wait)))
    .toSorted(compareRows);
}

/**
 * The header's number: how many sessions need you, the same number as the menu bar's (FR-4). A
 * session whose main agent and a sub-agent both wait has two rows and counts once (Q57).
 */
export function needsYouCount(sessions: readonly SessionSummary[]): number {
  return sessions.reduce((count, session) => count + (session.status === 'needs_you' ? 1 : 0), 0);
}

/** What the number says to assistive technology. */
export function countLabel(count: number): string {
  return count === 1 ? '1 session needs you' : `${count} sessions need you`;
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/**
 * The line under the empty state: what is working and idle, such as "2 working · 4 idle, across 3
 * projects"; "No live sessions" when nothing is.
 */
export function quietLine(sessions: readonly SessionSummary[]): string {
  const summary = homeSummary(sessions, { dayStartUs: 0 });
  const parts: string[] = [];
  if (summary.working.count > 0) parts.push(`${summary.working.count} working`);
  if (summary.idle.count > 0) parts.push(`${summary.idle.count} idle`);
  if (parts.length === 0) return 'No live sessions';
  return `${parts.join(' · ')}, across ${plural(summary.projects, 'project', 'projects')}`;
}

/** What the popover says with nothing waiting (Q17's "your nakama"). */
export const NOTHING_NEEDS_YOU = 'None of your nakama need you';

/** What it says with no agent connected. */
export const NOT_CONNECTED = {
  title: 'Nakama is not connected yet',
  hint: 'Connect Claude Code to see sessions that need you.',
  action: 'Connect Claude Code',
} as const;

/** The note at the top while replies are not built (RPL-2, RPL-5): every button points to it. */
export const REPLY_NOTE =
  'Answer in each session’s own app for now. Replying from Nakama comes in a later version.';

/** A disabled button's tooltip, naming the session's own app. */
export function answerInText(launcher: string | null): string {
  return `Replying from Nakama comes later. Answer in ${launcher ?? 'the session’s own app'} for now.`;
}

/** The header's note beside the count: how long the oldest ask has waited ("oldest 12m"). */
export const OLDEST = 'oldest';

/** The footer's buttons. */
export const OPEN_NAKAMA = 'Open Nakama';
export const QUIT_NAKAMA = 'Quit Nakama';
