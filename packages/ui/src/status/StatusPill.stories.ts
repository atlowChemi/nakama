import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { h } from 'vue';

import RelativeTime from '../time/RelativeTime.vue';
import StatusPill from './StatusPill.vue';

/** The status pill (SHL-1): a dot of its own shape and the status's label. */
const meta = {
  title: 'Components/Status/StatusPill',
  component: StatusPill,
  args: { status: 'needs_you', unread: false },
  argTypes: {
    status: { control: 'inline-radio', options: ['needs_you', 'working', 'idle', 'ended'] },
  },
} satisfies Meta<typeof StatusPill>;

export default meta;
type Story = StoryObj<typeof meta>;

export const NeedsYou: Story = {};

export const Working: Story = { args: { status: 'working' } };

export const Idle: Story = { args: { status: 'idle' } };

/** Unread is shown on Idle sessions only. */
export const Unread: Story = { args: { status: 'idle', unread: true } };

export const Ended: Story = { args: { status: 'ended' } };

/** Unread never wins over another status: a Working session with a new message stays Working. */
export const UnreadOnWorking: Story = { args: { status: 'working', unread: true } };

/**
 * With the time in the status after the label, as the conversation header shows it (PRD 08 FR-9):
 * "Needs you · 4m". The slot holds whatever follows the label.
 */
export const WithTime: Story = {
  render: (args) => ({
    setup: () => () =>
      h(StatusPill, args, () => [
        h('span', { 'aria-hidden': 'true' }, ' · '),
        h('span', { class: 'visually-hidden' }, ', '),
        h(RelativeTime, { sinceUs: (Date.now() - 4 * 60_000) * 1000 }),
      ]),
  }),
};

/** Every display status side by side, as a list would show them. */
export const AllStates: Story = {
  render: () => ({
    setup: () => () =>
      h(
        'ul',
        { class: 'sb-row', role: 'list' },
        (['needs_you', 'working', 'idle', 'unread', 'ended'] as const).map((display) =>
          h('li', { key: display }, [
            h(StatusPill, {
              status: display === 'unread' ? 'idle' : display,
              unread: display === 'unread',
            }),
          ]),
        ),
      ),
  }),
  parameters: { controls: { disable: true } },
};
