import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import ConversationDivider from './ConversationDivider.vue';

/** A point in the conversation, not a message: a labelled rule, with more under it if given. */
const meta = {
  title: 'Components/Conversation/ConversationDivider',
  component: ConversationDivider,
  args: { label: 'Interrupted' },
} satisfies Meta<typeof ConversationDivider>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The user interrupted the turn. The label is text, read in its place like any line. */
export const Interrupted: Story = {
  play: async ({ canvasElement }) => {
    const divider = canvasElement.querySelector('.conversation-divider');
    await expect(divider?.textContent?.trim()).toBe('Interrupted');
    await expect(divider).not.toHaveAttribute('aria-hidden');
    await expect(canvasElement.querySelector('[aria-hidden="true"]')).toBeNull();
  },
};

/** With more under it: the compaction summary's line. */
export const WithMore: Story = {
  args: { label: 'Conversation compacted · 162k → 18k tokens' },
  render: (args) => ({
    setup: () => () =>
      h(ConversationDivider, args, { default: () => h('p', 'Summary of the work so far.') }),
  }),
};
