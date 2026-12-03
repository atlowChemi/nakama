import { describe, expect, it } from 'vitest';

import { type PlanStepState, planHeading, planProgress } from './plan';

const steps = (...states: PlanStepState[]) =>
  states.map((state, index) => ({ text: `Step ${index + 1}`, state }));

describe('plan progress', () => {
  it('names the step being worked on, as the Agents board does', () => {
    const progress = planProgress(steps('done', 'current', 'next', 'next'));
    expect(progress).toEqual({ current: 2, done: 1, total: 4 });
    expect(planHeading(progress)).toBe('Plan · step 2 of 4');
  });

  it('takes the first step worked on when there are several', () => {
    expect(planProgress(steps('current', 'done', 'current')).current).toBe(1);
  });

  it('counts the steps done when none is being worked on', () => {
    expect(planHeading(planProgress(steps('done', 'next', 'next')))).toBe('Plan · 1 of 3 done');
    expect(planHeading(planProgress(steps('next', 'next')))).toBe('Plan · 0 of 2 done');
    expect(planHeading(planProgress(steps('done', 'done')))).toBe('Plan · all 2 done');
  });

  it('has no progress without steps', () => {
    expect(planHeading(planProgress([]))).toBe('Plan');
  });
});
