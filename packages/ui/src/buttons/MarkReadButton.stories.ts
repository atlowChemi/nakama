import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h } from 'vue';

import MarkReadButton from './MarkReadButton.vue';

function button(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('[data-test="mark-read"]');
  if (!found) throw new Error('no Mark as read button');
  return found;
}

/**
 * Marks something read, such as an Unread session (SHL-D2). On Home it takes the place of a row's
 * time while the row is hovered or focused. Its name says which item it marks.
 */
const meta = {
  title: 'Components/Buttons/MarkReadButton',
  component: MarkReadButton,
  args: { subject: 'Rate-limit headers in the API docs', onMark: fn() },
} satisfies Meta<typeof MarkReadButton>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {
  play: async ({ canvasElement, args }) => {
    const mark = button(canvasElement);
    await expect(mark).toHaveAccessibleName('Mark as read: Rate-limit headers in the API docs');
    // Drawn 36 px tall, as every button (Q31); the 44 px hit area is checked after every story.
    await expect(mark.getBoundingClientRect().height).toBe(36);
    await userEvent.click(mark);
    await expect(args.onMark).toHaveBeenCalledOnce();
  },
};

/** Without a subject, the name is the label alone. */
export const NoSubject: Story = {
  args: { subject: null },
  play: async ({ canvasElement }) => {
    await expect(button(canvasElement)).toHaveAccessibleName('Mark as read');
  },
};

/** Pressed from the keyboard: a real button, reached with Tab. */
export const Keyboard: Story = {
  render: (args) => ({ setup: () => () => h(MarkReadButton, args) }),
  play: async ({ canvasElement, args }) => {
    await userEvent.tab();
    await expect(button(canvasElement)).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    await expect(args.onMark).toHaveBeenCalledOnce();
  },
};
