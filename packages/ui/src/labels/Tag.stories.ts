import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';

import { LOAD_MARGIN_MS } from '../test-utils/layout';
import { SHOW_DELAY_MS } from '../tooltip/useTooltip';
import Tag from './Tag.vue';

/** A small filled label, such as the tool that reports a session when it is not Claude Code. */
const meta = {
  title: 'Components/Labels/Tag',
  component: Tag,
  args: { text: 'Cursor', description: null, max: 16 },
} satisfies Meta<typeof Tag>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Short: Story = {};

/** Longer than 16 characters: cut, with the whole label in the tooltip. */
export const Cut: Story = {
  args: { text: 'A very long agent name indeed' },
  play: async ({ canvasElement }) => {
    const tag = canvasElement.querySelector<HTMLElement>('[data-test="tag"]')!;
    await expect(tag.querySelector('[aria-hidden="true"]')).toHaveTextContent('A very long age…');
    await userEvent.hover(tag);
    await waitFor(
      () => {
        const open = document.querySelector('[data-test="tooltip"][data-open]');
        if (!open) throw new Error('no tooltip');
        return expect(open).toHaveTextContent('A very long agent name indeed');
      },
      { timeout: SHOW_DELAY_MS + LOAD_MARGIN_MS },
    );
  },
};

/** With more about it: the process behind an unknown tool. */
export const WithDescription: Story = {
  args: { text: 'Unknown tool', description: 'Reported by node' },
};
