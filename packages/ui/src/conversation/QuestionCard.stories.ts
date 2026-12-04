import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import QuestionCard from './QuestionCard.vue';

const RUNTIME = {
  header: 'Runtime',
  question: 'Which runtime should the new service use?',
  multiSelect: false,
  options: ['Node', 'Bun', 'Deno'],
  picked: ['Bun'],
};

const CHECKS = {
  header: 'Checks',
  question: 'Which checks should run before each commit?',
  multiSelect: true,
  options: ['Lint', 'Types', 'Unit tests', 'Stories'],
  picked: ['Lint', 'Types'],
};

/**
 * Questions an agent asked (its question tool), read-only: each question with its options, the
 * picked ones marked in words as well as weight, and what became of them.
 */
const meta = {
  title: 'Components/Conversation/QuestionCard',
  component: QuestionCard,
  args: { title: 'Claude asked', questions: [RUNTIME], state: 'answered' },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '560px' } }, [h(QuestionCard, args)]),
  }),
} satisfies Meta<typeof QuestionCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One question, answered with one of its options. */
export const Answered: Story = {
  play: async ({ canvasElement }) => {
    const picked = canvasElement.querySelector('.question-card-picked');
    await expect(picked?.textContent).toBe('Picked: Bun');
    await expect(canvasElement.textContent).toContain('Answered');
  },
};

/** Still waiting for the user: the card is tinted. */
export const Pending: Story = {
  args: { questions: [{ ...RUNTIME, picked: [] }], state: 'pending' },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain('Waiting for an answer');
    await expect(canvasElement.querySelector('.question-card-picked')).toBeNull();
  },
};

/** Several questions, one picking several options and one answered in the user's own words. */
export const Several: Story = {
  args: {
    questions: [CHECKS, { ...RUNTIME, picked: [], other: 'Whatever the repo already uses' }],
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelectorAll('.question-card-picked')).toHaveLength(2);
    await expect(canvasElement.textContent).toContain('Answered: Whatever the repo already uses');
  },
};

/** The user skipped the question. */
export const Skipped: Story = {
  args: { questions: [{ ...RUNTIME, picked: [], skipped: true }], state: 'skipped' },
};

/** The user dismissed it. */
export const Dismissed: Story = {
  args: { questions: [{ ...RUNTIME, picked: [] }], state: 'declined' },
};
