/**
 * An agent's plan as a list shows it (PRD 08 FR-10, PRD 04 FR-9): its steps in order, each done,
 * the one being worked on, or still to do. The package never imports the app's bindings (ADR
 * 0002), so it declares the step's states itself; the app maps its plan onto them, whatever the
 * plan came from (Claude Desktop's `update_plan`, or a transcript).
 */

/** Where a step stands: done, being worked on, or still to do. */
export type PlanStepState = 'done' | 'current' | 'next';

/** One step of a plan, as shown. */
export interface PlanStepView {
  /** What the step does: agent output, shown as text only. */
  readonly text: string;
  readonly state: PlanStepState;
}

/** How far a plan has come. */
export interface PlanProgress {
  /** The step being worked on, counted from 1; null when none is. */
  readonly current: number | null;
  /** How many steps are done. */
  readonly done: number;
  readonly total: number;
}

/** How far `steps` have come: the first step being worked on, and how many are done. */
export function planProgress(steps: readonly PlanStepView[]): PlanProgress {
  const index = steps.findIndex((step) => step.state === 'current');
  return {
    current: index === -1 ? null : index + 1,
    done: steps.filter((step) => step.state === 'done').length,
    total: steps.length,
  };
}

/**
 * The plan's heading, with its progress: "Plan · step 2 of 4" while a step is worked on (as the
 * Agents board says it), else how many are done ("Plan · 1 of 4 done", "Plan · all 4 done").
 */
export function planHeading(progress: PlanProgress): string {
  if (progress.total === 0) return 'Plan';
  if (progress.current !== null) return `Plan · step ${progress.current} of ${progress.total}`;
  if (progress.done === progress.total) return `Plan · all ${progress.total} done`;
  return `Plan · ${progress.done} of ${progress.total} done`;
}

/** What screen readers hear before a step's text, since its mark is drawn. */
export const STEP_STATE_LABEL: Readonly<Record<PlanStepState, string>> = {
  done: 'Done',
  current: 'In progress',
  next: 'To do',
};
