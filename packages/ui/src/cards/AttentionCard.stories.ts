import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import CodeBlock from '../blocks/CodeBlock.vue';
import RelativeTime from '../time/RelativeTime.vue';
import AttentionCard from './AttentionCard.vue';

const MINUTE_US = 60 * 1_000_000;

/** Four minutes before the story renders, so the wait reads "4m". */
function fourMinutesAgo(): number {
  return Date.now() * 1000 - 4 * MINUTE_US;
}

function context(title: string) {
  return [
    h(
      'p',
      { style: { color: 'var(--color-muted)', fontSize: 'var(--text-xs)' } },
      'alpha · Terminal',
    ),
    h('h3', { style: { fontSize: 'var(--text-base)' } }, title),
  ];
}

/**
 * Something an agent waits on you for: a permission or a question, how long it has waited, where
 * it comes from, the ask and its answers. The screen fills the slots.
 */
const meta = {
  title: 'Components/Cards/AttentionCard',
  component: AttentionCard,
  args: { kind: 'Permission' },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { maxWidth: '380px' } }, [
        h(AttentionCard, args, {
          time: () => h(RelativeTime, { sinceUs: fourMinutesAgo() }),
          context: () => context('Hook helper'),
          default: () => [
            h('p', 'Wants to run Bash'),
            h(CodeBlock, { code: 'cargo add serde --features derive' }),
          ],
          actions: () => [
            h('button', { type: 'button', class: 'btn btn-primary' }, 'Allow once'),
            h('button', { type: 'button', class: 'btn' }, 'Deny'),
          ],
          footer: () => [
            h('span', 'Answer in Terminal for now.'),
            h('a', { href: '#', class: 'btn' }, 'Open conversation'),
          ],
        }),
      ]),
  }),
} satisfies Meta<typeof AttentionCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Permission: Story = {
  play: async ({ canvasElement }) => {
    const kind = canvasElement.querySelector('[data-test="attention-kind"]');
    await expect(kind).toHaveTextContent('Permission');
    await expect(canvasElement.querySelector('[data-test="attention-time"]')).toHaveTextContent(
      '4m',
    );
  },
};

/** A question with the agent's options as buttons, wrapping onto a second line. */
export const Question: Story = {
  args: { kind: 'Question' },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { maxWidth: '320px' } }, [
        h(AttentionCard, args, {
          time: () => h(RelativeTime, { sinceUs: fourMinutesAgo() }),
          context: () => context('Stream review'),
          default: () => h('p', 'Which name should the new module have?'),
          actions: () =>
            ['stream', 'events', 'feed', 'timeline'].map((label) =>
              h('button', { type: 'button', class: 'btn' }, label),
            ),
        }),
      ]),
  }),
};

/** Only the kind and the ask: every other part is optional. */
export const Minimal: Story = {
  args: { kind: 'Question' },
  render: (args) => ({
    setup: () => () => h(AttentionCard, args, () => h('p', 'Continue?')),
  }),
};
