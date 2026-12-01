import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { h } from 'vue';

import CountCard from './CountCard.vue';

/** A count of sessions in one status, with a line under it. A list item: render it in a list. */
const meta = {
  title: 'Components/Cards/CountCard',
  component: CountCard,
  args: { status: 'working', label: 'Working', count: 3, alert: false },
  render: (args) => ({
    setup: () => () =>
      h('ul', { class: 'sb-row', role: 'list' }, [h(CountCard, args, () => 'tests, docs')]),
  }),
} satisfies Meta<typeof CountCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Working: Story = {};

/** Something waits on you: tinted amber. */
export const NeedsYou: Story = {
  args: { status: 'needs_you', label: 'Needs you', count: 2, alert: true },
};

export const Idle: Story = { args: { status: 'idle', label: 'Idle', count: 0 } };
