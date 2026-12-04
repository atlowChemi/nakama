import type { SessionSummary } from '../bindings';
import { picksOptions, type QuestionReply } from '../replies/questions';
import {
  compareNeeds,
  type HeldMessageNeed,
  needOf,
  type PermissionNeed,
  type QuestionNeed,
  waitsOf,
} from '../screens/home/needs';
import { homeSummary } from '../screens/home/summary';

export { HELD_MESSAGE_ASK, KIND_LABEL, PERMISSION_ACTIONS } from '../screens/home/needs';

/**
 * The menu bar popover's model (PRD 06 FR-5, the SHL-D1 board): one row per wait (Q53), oldest
 * first, so a new ask joins at the bottom and nothing above it moves under the pointer. A row is
 * Home's Needs you card ([`needOf`], tool label included) with what the popover adds: how a
 * question is answered from a narrow row. Pure functions, so the components only render. Every
 * string from a session (title, tool, command, question, options) is agent output: render it as
 * text only, never as HTML.
 */

/** The most options a question shows as buttons of its own; more get one "Choose in Nakama". */
export const MAX_INLINE_OPTIONS = 3;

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

export type PermissionRow = PermissionNeed;

export interface QuestionRow extends QuestionNeed {
  readonly answers: Answers;
}

/** A message held for approval in the session (Q86): no answers, only Open. */
export type HeldMessageRow = HeldMessageNeed;

export type PopoverRow = PermissionRow | QuestionRow | HeldMessageRow;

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

/** Every row the popover shows: one per wait of every session that needs you, oldest first. */
export function popoverRows(sessions: readonly SessionSummary[]): PopoverRow[] {
  const rows: PopoverRow[] = [];
  for (const session of sessions) {
    for (const wait of waitsOf(session)) {
      const need = needOf(session, wait, null);
      if (need.kind !== 'question') {
        rows.push(need);
      } else {
        // Untrimmed, as the agent wrote them: a pick sends its label back, and the backend and
        // `useAnswers` take only a label the question offers, exactly.
        const options = need.options.map((option) => option.label);
        rows.push({ ...need, answers: answersOf(options, need.multiSelect) });
      }
    }
  }
  return rows.toSorted(compareNeeds);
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

/**
 * The note at the top of the popover, when a question shows its options but they cannot be used:
 * Claude Code's own questions and MCP forms are answered in the session (PRD 09 FR-15). Those
 * disabled buttons point to it. Permissions (RPL-2) and end-of-turn questions (RPL-5) are
 * answered from their rows.
 */
export const REPLY_NOTE = 'Some questions can only be answered in their session.';

/**
 * Whether the note at the top is shown: a question shows its options as disabled buttons, its
 * reply being `session` (`replyOf`).
 */
export function showsReplyNote(
  rows: readonly PopoverRow[],
  replyOf: (row: QuestionRow) => QuestionReply,
): boolean {
  return rows.some(
    (row) =>
      row.kind === 'question' && row.answers.mode === 'inline' && !picksOptions(replyOf(row)),
  );
}

/** A disabled option's tooltip, naming the session's own app. */
export function answerInText(launcher: string | null): string {
  return launcher ? `Answer in the session, in ${launcher}.` : 'Answer in the session.';
}

/** The header's note beside the count: how long the oldest ask has waited ("oldest 12m"). */
export const OLDEST = 'oldest';

/** The footer's buttons. */
export const OPEN_NAKAMA = 'Open Nakama';
export const QUIT_NAKAMA = 'Quit Nakama';
