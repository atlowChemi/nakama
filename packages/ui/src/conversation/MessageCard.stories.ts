import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import MessageCard from './MessageCard.vue';

const TEXT = 'Run the tests, then fix the failing one in the parser.';

/**
 * A message in a conversation: who wrote it, an optional mark and time, then the message. The
 * user's own prompts are tinted; messages from other sessions sit on a plain card.
 */
const meta = {
  title: 'Components/Conversation/MessageCard',
  component: MessageCard,
  args: { author: 'You', tone: 'own', time: '10:42', datetime: '2026-12-03T10:42:00Z' },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { maxWidth: '560px' } }, [
        h(MessageCard, args, { default: () => h('p', { style: { margin: 0 } }, TEXT) }),
      ]),
  }),
} satisfies Meta<typeof MessageCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The user's own prompt. */
export const Own: Story = {
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('article')?.textContent).toContain(TEXT);
    await expect(canvasElement.querySelector('time')).toHaveAttribute(
      'datetime',
      '2026-12-03T10:42:00Z',
    );
  },
};

/** A message Nakama sent, marked so. */
export const SentFromNakama: Story = { args: { mark: 'Sent from Nakama' } };

/** A message from another session, with its sender. */
export const FromAnotherSession: Story = {
  args: { author: 'Message from another session', mark: 'reviewer', tone: 'other' },
};

/** A long unbroken word wraps instead of widening the card. */
export const LongWord: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { maxWidth: '320px' } }, [
        h(MessageCard, args, { default: () => `see ${'x'.repeat(200)}` }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const card = canvasElement.querySelector('article')!;
    await expect(card.scrollWidth).toBeLessThanOrEqual(card.clientWidth + 1);
  },
};
