import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, within } from 'storybook/test';

import RelativeTime from './RelativeTime.vue';

/** An instant `seconds` before now, in epoch microseconds, as the backend sends it. */
function agoUs(seconds: number): number {
  return (Date.now() - seconds * 1000) * 1000;
}

/**
 * A live relative time (SHL-1): short on screen ("4m"), in words for screen readers
 * ("4 minutes"), ticking on its own.
 */
const meta = {
  title: 'Components/Time/RelativeTime',
  component: RelativeTime,
  args: { sinceUs: agoUs(240), ago: false },
} satisfies Meta<typeof RelativeTime>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Seconds: Story = { args: { sinceUs: agoUs(12) } };

export const Minutes: Story = {
  play: async ({ canvasElement }) => {
    const time = canvasElement.querySelector('time');
    await expect(time).not.toBeNull();
    await expect(time?.getAttribute('datetime')).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    // Screen readers hear the long form; the short one is hidden from them.
    await expect(within(canvasElement).getByText(/minutes?/)).toBeInTheDocument();
  },
};

export const Hours: Story = { args: { sinceUs: agoUs(3 * 3600 + 120) } };

export const Days: Story = { args: { sinceUs: agoUs(2 * 86_400 + 3600) } };

/** With "ago", as in "updated 4m ago". */
export const Ago: Story = { args: { ago: true } };
