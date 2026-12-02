import type { Meta, StoryObj } from '@storybook/vue3-vite';

import { liveSessions } from '../../test-utils/backend';
import { agoUs, fixture, NOW_MS, summary } from './fixtures';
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

/** Two Idle sessions are Unread: the figure counts them, and the sub-line says so first (HOM-5). */
export const WithUnread: Story = {
  args: {
    summary: countsOf(
      liveSessions(
        [
          ...fixture(),
          summary('u1', { unread: true, last_message_at: agoUs(30) }),
          summary('u2', { unread: true, last_message_at: agoUs(90) }),
        ],
        NOW_MS,
      ),
    ),
  },
};

/** Unread, and nothing ended today. */
export const UnreadNoneEnded: Story = {
  args: {
    summary: countsOf(
      liveSessions([summary('u1', { unread: true, last_message_at: agoUs(30) })], NOW_MS),
    ),
  },
};
