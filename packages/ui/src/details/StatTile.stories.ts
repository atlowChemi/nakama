import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import StatTile from './StatTile.vue';

/** A small figure with its label, as the details rail's session usage (PRD 08 FR-10). */
const meta = {
  title: 'Components/Details/StatTile',
  component: StatTile,
  args: { label: 'Tokens', value: '2.4M' },
} satisfies Meta<typeof StatTile>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};

/** Not known yet: a dash that screen readers hear as "not available". */
export const NoValue: Story = {
  args: { value: null },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain('not available');
  },
};

/** Two side by side, as the rail shows tokens and API-equivalent cost. */
export const Pair: Story = {
  render: () => ({
    setup: () => () =>
      h(
        'div',
        {
          style: {
            display: 'grid',
            gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
            gap: '8px',
            width: '260px',
          },
        },
        [
          h(StatTile, { label: 'Tokens', value: null }),
          h(StatTile, { label: 'API-equivalent', value: null }),
        ],
      ),
  }),
};
