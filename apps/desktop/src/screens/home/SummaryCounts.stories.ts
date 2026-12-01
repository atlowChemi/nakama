import type { Meta, StoryObj } from '@storybook/vue3-vite';

import { liveSessions } from '../../test-utils/backend';
import { fixture, NOW_MS } from './fixtures';
import { dayStartUs, homeSummary } from './summary';
import SummaryCounts from './SummaryCounts.vue';

/** Home's counts (HOM-2) for some sessions, as of now. */
function countsOf(sessions: Parameters<typeof homeSummary>[0]) {
  return homeSummary(sessions, { dayStartUs: dayStartUs(Date.now()) });
}

/** Home's summary counts (HOM-2): Needs you, Working, Idle and ended today. */
const meta = {
  title: 'Screens/Home/SummaryCounts',
  component: SummaryCounts,
  args: { summary: countsOf(liveSessions(fixture(), NOW_MS)) },
} satisfies Meta<typeof SummaryCounts>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Sessions in every status: Needs you is tinted, with its longest wait. */
export const Default: Story = {};

/** Nothing waits on you and nothing runs. */
export const Quiet: Story = {
  args: {
    summary: countsOf(
      liveSessions(
        fixture().filter((session) => session.status === 'idle'),
        NOW_MS,
      ),
    ),
  },
};
