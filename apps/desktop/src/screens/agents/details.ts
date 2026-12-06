import type { DetailItem } from '@nakama/ui/details/details';
import type { PlanStepState, PlanStepView } from '@nakama/ui/plan/plan';

import type {
  Plan,
  PlanStepStatus,
  RevealError,
  SessionProcess,
  SessionSummary,
  Timestamp,
} from '../../bindings';
import { displayPath, projectFolder } from '../home/projects';

/**
 * The details rail (PRD 08 FR-10) and the header's mode, from a session's summary. Pure functions,
 * so the components only render. Every string that comes from a session (paths, mode, effort,
 * plan steps) is agent output: render it as text only, never as HTML.
 */

/** Blank reads as none. */
function text(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed === undefined || trimmed === '' ? null : trimmed;
}

/**
 * Claude Code's permission modes in words. A mode Nakama does not know shows as the agent named it.
 */
const MODE_LABEL: Readonly<Record<string, string>> = {
  default: 'default',
  acceptEdits: 'accept edits',
  plan: 'plan',
  auto: 'auto',
  dontAsk: 'don’t ask',
  bypassPermissions: 'bypass permissions',
};

/** A permission mode in words ("accept edits"); null when the agent reported none. */
export function modeLabel(mode: string | null): string | null {
  const named = text(mode);
  return named === null ? null : (MODE_LABEL[named] ?? named);
}

/** The header's mode, as the Agents board writes it: "auto mode"; null when none is known. */
export function headerMode(session: Pick<SessionSummary, 'permission_mode'>): string | null {
  const label = modeLabel(session.permission_mode);
  return label === null ? null : `${label} mode`;
}

/**
 * The rail's mode and effort, as on the board: "auto · high effort". Either alone when the other
 * is not known; null when neither is.
 */
export function modeText(
  session: Pick<SessionSummary, 'permission_mode' | 'effort'>,
): string | null {
  const effort = text(session.effort);
  const parts = [modeLabel(session.permission_mode), effort === null ? null : `${effort} effort`];
  const known = parts.filter((part) => part !== null);
  return known.length === 0 ? null : known.join(' · ');
}

/**
 * The process, as on the board: "PID 17013 · alive" while liveness follows it, "· exited" once it
 * exited, and the PID alone when Nakama does not follow it (another agent's process, or a session
 * that ended for another reason).
 */
export function processText(process: SessionProcess | null): string | null {
  if (!process) return null;
  const pid = `PID ${process.pid}`;
  if (process.liveness === 'running') return `${pid} · alive`;
  if (process.liveness === 'exited') return `${pid} · exited`;
  return pid;
}

/**
 * When the session started, from its first event: the time ("09:12") on the day it is, else the
 * date as well ("2 Dec, 09:12"), in the user's locale.
 */
export function startedText(firstEventUs: number, nowMs: number): string {
  const started = new Date(firstEventUs / 1000);
  const now = new Date(nowMs);
  const time = started.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  if (started.toDateString() === now.toDateString()) return time;
  const sameYear = started.getFullYear() === now.getFullYear();
  const date = started.toLocaleDateString(undefined, {
    day: 'numeric',
    month: 'short',
    ...(sameYear ? {} : { year: 'numeric' }),
  });
  return `${date}, ${time}`;
}

/** What the rail says for a fact the session has not reported. */
export const UNKNOWN = 'Not reported';

/**
 * The rail's session facts, in the board's order: state, launched by, directory, mode and
 * effort, process, start time (PRD 08 FR-10). The state's value is its label; the rail adds the
 * live time in status beside it. The directory is the folder the session started in, as Home
 * groups it, never the shell's latest `cd`.
 */
export function railItems(
  session: SessionSummary,
  statusLabel: string,
  home: string | null,
  nowMs: number,
): DetailItem[] {
  const folder = projectFolder(session);
  return [
    { id: 'state', label: 'State', value: statusLabel },
    { id: 'launcher', label: 'Launched by', value: text(session.launcher?.name) ?? UNKNOWN },
    {
      id: 'directory',
      label: 'Directory',
      value: folder === null ? UNKNOWN : displayPath(folder, home),
    },
    { id: 'mode', label: 'Mode', value: modeText(session) ?? UNKNOWN },
    { id: 'process', label: 'Process', value: processText(session.process) ?? UNKNOWN },
    { id: 'started', label: 'Started', value: startedText(session.first_event_at, nowMs) },
  ];
}

const STEP_STATE: Readonly<Record<PlanStepStatus, PlanStepState>> = {
  completed: 'done',
  in_progress: 'current',
  pending: 'next',
};

/**
 * The plan the rail shows (PRD 04 FR-9): its steps with their state, or null when the session
 * shared none. Claude Desktop's `update_plan` and Claude Code's `TodoWrite` reach Nakama this way;
 * the transcript reader (CNV-1) will produce the same `Plan` from `TaskCreate` and `TaskUpdate`.
 * Blank steps are left out.
 */
export function railPlan(plan: Plan | null): PlanStepView[] | null {
  const steps = (plan?.steps ?? [])
    .map((step) => ({ text: text(step.content), state: STEP_STATE[step.status] }))
    .filter((step): step is PlanStepView => step.text !== null);
  return steps.length === 0 ? null : steps;
}

/** The plan as a conversation's transcript leaves it, and when it last changed, in milliseconds. */
export interface ConversationPlan {
  plan: Plan;
  atMs: number | null;
}

/**
 * The plan the rail shows: the newer of the one the hooks reported (`hooks`, changed at `hooksAt`,
 * in microseconds) and the one the transcript leaves (`transcript`), which also has what ran while
 * Nakama missed the hooks. A transcript plan with no time loses to a hooks plan with one; an
 * emptied transcript plan, when newer, shows none.
 */
export function shownPlan(
  hooks: Plan | null,
  hooksAt: Timestamp | null,
  transcript: ConversationPlan | null,
): Plan | null {
  if (!transcript) return hooks;
  if (hooks && hooksAt !== null && (transcript.atMs === null || hooksAt / 1000 > transcript.atMs)) {
    return hooks;
  }
  return transcript.plan;
}

/** What the rail says when the session shared no plan. */
export const NO_PLAN = {
  title: 'No plan shared',
  hint: 'When the agent keeps a plan, its steps and progress show here.',
} as const;

/** The usage slot until token and cost tracking fills it (USG-6). */
export const USAGE = {
  heading: 'Session usage',
  tokens: 'Tokens',
  cost: 'API-equivalent',
  note: 'Tokens and cost show here in a later version.',
} as const;

/** The reveal button's label, as on the board. */
export const REVEAL_LABEL = 'Reveal transcript in Finder';

/** Why the reveal button does nothing, when the session reported no transcript. */
export const NO_TRANSCRIPT = 'This session reported no transcript file.';

/** Why the transcript could not be revealed, in words. */
export function revealErrorText(error: RevealError): string {
  if (error.kind === 'storage') return `The session could not be read: ${error.message}`;
  if (error.kind === 'failed') return `Finder could not show the transcript: ${error.message}`;
  if (error.kind === 'unavailable') return 'Nakama could not open its session database.';
  if (error.kind === 'no_session') return 'Nakama no longer has this session.';
  if (error.kind === 'no_transcript') return NO_TRANSCRIPT;
  return 'The transcript file is not there any more.';
}
