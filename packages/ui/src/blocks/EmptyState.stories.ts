import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { h } from 'vue';

import EmptyState from './EmptyState.vue';

/** A block in place of content: what is (not) here, and what to do about it. */
const meta = {
  title: 'Components/Blocks/EmptyState',
  component: EmptyState,
  args: {
    title: 'No sessions yet',
    hint: 'Sessions show up here, under their project, as soon as they start.',
    note: null,
    tone: 'empty',
  },
} satisfies Meta<typeof EmptyState>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Empty: Story = {};

/** A second, quieter line. */
export const WithNote: Story = {
  args: { note: 'They appear once the source is connected.' },
};

/** With a button to do something about it. */
export const WithAction: Story = {
  args: { title: 'Nothing connected', hint: 'Connect a source and its sessions show up here.' },
  render: (args) => ({
    setup: () => () =>
      h(EmptyState, args, {
        action: () => h('button', { type: 'button', class: 'btn btn-primary' }, 'Connect'),
      }),
  }),
};

/** Something to know about, above content: a solid outline, announced when it appears. */
export const Notice: Story = {
  args: {
    tone: 'notice',
    role: 'status',
    title: 'The source may not be reporting',
    hint: 'Nothing has arrived from it for a few minutes.',
  },
};

/** The whole of a small surface (a popover with nothing in it): centred, no outline, a drawing. */
export const Plain: Story = {
  args: {
    tone: 'plain',
    title: 'Nothing here',
    hint: 'Two sessions working, across one project.',
  },
  render: (args) => ({
    setup: () => () =>
      h(EmptyState, args, {
        icon: () =>
          h('svg', { width: 28, height: 28, viewBox: '0 0 24 24' }, [
            h('circle', {
              cx: 12,
              cy: 12,
              r: 8,
              fill: 'none',
              stroke: 'currentColor',
              'stroke-width': 1.6,
            }),
          ]),
        action: () => h('button', { type: 'button', class: 'btn btn-primary' }, 'Connect'),
      }),
  }),
};
