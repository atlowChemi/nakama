import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { h } from 'vue';

import type { DisplayStatus } from './status';
import StatusDot from './StatusDot.vue';

/**
 * The status dot (SHL-1): each status has its own shape, so status never rests on hue alone
 * (PRD 06 FR-13). `StatusDot.webkit.test.ts` checks the shapes differ in grayscale.
 */
const meta = {
  title: 'Components/Status/StatusDot',
  component: StatusDot,
  args: { status: 'needs_you', unread: false, decorative: false },
  argTypes: {
    status: { control: 'inline-radio', options: ['needs_you', 'working', 'idle', 'ended'] },
  },
} satisfies Meta<typeof StatusDot>;

export default meta;
type Story = StoryObj<typeof meta>;

export const NeedsYou: Story = {};

export const Working: Story = { args: { status: 'working' } };

export const Idle: Story = { args: { status: 'idle' } };

export const Unread: Story = { args: { status: 'idle', unread: true } };

export const Ended: Story = { args: { status: 'ended' } };

/** A custom accessible name, for a dot shown without its label. */
export const CustomLabel: Story = { args: { status: 'working', label: 'Working on tests' } };

const DISPLAY: readonly DisplayStatus[] = ['needs_you', 'working', 'idle', 'unread', 'ended'];

/** Every shape, drawn large (`--status-dot-size`) to compare them. */
export const Shapes: Story = {
  render: () => ({
    setup: () => () =>
      h(
        'ul',
        { class: 'sb-row', role: 'list', style: { '--status-dot-size': '24px' } },
        DISPLAY.map((display) =>
          h('li', { key: display }, [
            h(StatusDot, {
              status: display === 'unread' ? 'idle' : display,
              unread: display === 'unread',
            }),
          ]),
        ),
      ),
  }),
  parameters: { controls: { disable: true } },
};
