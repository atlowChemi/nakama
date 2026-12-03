import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import DetailSection from '../details/DetailSection.vue';
import { planHeading, planProgress, type PlanStepView } from './plan';
import PlanSteps from './PlanSteps.vue';

const WORKING: PlanStepView[] = [
  { text: 'Add the migration for the new column', state: 'done' },
  { text: 'Check the results of both test runs', state: 'current' },
  { text: 'Update the API docs', state: 'next' },
  { text: 'Prepare the release notes', state: 'next' },
];

/** An agent's plan (PRD 08 FR-10): each step done, being worked on, or still to do. */
const meta = {
  title: 'Components/Plan/PlanSteps',
  component: PlanSteps,
  args: { steps: WORKING },
} satisfies Meta<typeof PlanSteps>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Under its heading with progress, as the details rail shows it: "Plan · step 2 of 4". */
export const WithHeading: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { width: '260px' } }, [
        h(DetailSection, { heading: planHeading(planProgress(args.steps)) }, () => [
          h(PlanSteps, args),
        ]),
      ]),
  }),
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('h2')?.textContent).toBe('Plan · step 2 of 4');
    const current = canvasElement.querySelector('[data-state="current"]');
    await expect(current?.textContent).toBe('In progress: Check the results of both test runs');
  },
};

/** Every step done. */
export const AllDone: Story = {
  args: { steps: WORKING.map((step) => ({ text: step.text, state: 'done' as const })) },
};

/** A long step in a narrow rail wraps; it never widens the column. */
export const LongStep: Story = {
  args: {
    steps: [
      {
        text: 'Migrate the push notification service to the new provider and drop the legacy SDK everywhere it is still imported',
        state: 'current',
      },
      { text: 'Done', state: 'next' },
    ],
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { width: '220px' } }, [h(PlanSteps, args)]),
  }),
  play: async ({ canvasElement }) => {
    const list = canvasElement.querySelector<HTMLElement>('[data-test="plan-steps"]')!;
    await expect(list.scrollWidth).toBeLessThanOrEqual(220);
  },
};
