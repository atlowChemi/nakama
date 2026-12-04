import { outside } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h } from 'vue';

import type { Attention, AttentionRequest } from '../../bindings';
import { liveSessions } from '../../test-utils/backend';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import { HELD_MESSAGE, type PendingAsk, pendingOf } from './pending';
import PendingAskCard from './PendingAskCard.vue';

/** The card for one wait, its time moved to the real now so the wait reads the same every run. */
function ask(request: AttentionRequest, wait: Partial<Attention> = {}): PendingAsk {
  const attention: Attention = {
    request,
    since: agoUs(240),
    agent_id: null,
    mcp_server: null,
    ...wait,
  };
  const [session] = liveSessions(
    [summary('story', { status: 'needs_you', attention, attentions: [attention] })],
    NOW_MS,
  );
  return pendingOf(session!, session!.attentions[0]!);
}

/** Nothing in the card spills past it, at the story's width. */
async function fitsTheCard(canvas: HTMLElement): Promise<void> {
  const card = canvas.querySelector('[data-test="pending-ask"]');
  if (!card) throw new Error('no card');
  await expect(outside(card, [...card.querySelectorAll('p, h3, pre, button')])).toEqual([]);
  await expect(card.scrollWidth).toBeLessThanOrEqual(card.clientWidth);
}

/**
 * What the open session waits on, after its conversation (PRD 08 FR-5, CNV-5): Home's card for
 * the wait, headed by who asks. Its buttons are shown but cannot be used until replies land
 * (RPL-2b, RPL-5): then `answerable` turns them on, and they send `decide` and `pick`.
 */
const meta = {
  title: 'Screens/Agents/PendingAskCard',
  component: PendingAskCard,
  args: {
    ask: ask({ type: 'permission', tool_name: 'Bash', summary: 'cargo add serde' }),
    asker: 'Claude is asking',
    launcher: 'Terminal',
    onDecide: fn(),
    onPick: fn(),
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '560px' } }, [h(PendingAskCard, args)]),
  }),
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
  },
} satisfies Meta<typeof PendingAskCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Wants to run a command: Allow once and Deny, not usable yet. */
export const Permission: Story = {
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    const [allow] = canvasElement.querySelectorAll<HTMLElement>('[data-test="pending-ask-action"]');
    await expect(allow?.getAttribute('aria-disabled')).toBe('true');
    await userEvent.click(allow!);
    await expect(args.onDecide).not.toHaveBeenCalled();
  },
};

/** A question with its options, one with a description. */
export const Question: Story = {
  args: {
    ask: ask({
      type: 'question',
      origin: 'ask_user_question',
      question: 'Which name should the new module have?',
      options: [
        { label: 'stream' },
        { label: 'tail', description: 'Shorter, and matches the reader' },
        { label: 'No' },
      ],
    }),
  },
};

/** A sub-agent's question that takes several options. */
export const SubAgent: Story = {
  args: {
    asker: 'A sub-agent is asking',
    ask: ask(
      {
        type: 'question',
        origin: 'ask_user_question',
        question: 'Which checks should run?',
        options: [{ label: 'Unit' }, { label: 'Stories' }],
        multi_select: true,
      },
      { agent_id: 'agent-1' },
    ),
  },
};

/** A peer message the session holds for approval (Q86): approved in the session, no buttons. */
export const HeldMessage: Story = {
  args: { ask: ask({ type: 'permission', message: HELD_MESSAGE }) },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(canvasElement.querySelectorAll('button')).toHaveLength(0);
  },
};

/** Once replies land (RPL-2b): the buttons answer. */
export const Answerable: Story = {
  args: { answerable: true },
  play: async ({ canvasElement, args }) => {
    const [allow, deny] = canvasElement.querySelectorAll<HTMLElement>(
      '[data-test="pending-ask-action"]',
    );
    await expect(allow?.hasAttribute('aria-disabled')).toBe(false);
    await expect(canvasElement.querySelector('[data-test="pending-ask-note"]')).toBeNull();
    await userEvent.click(allow!);
    await userEvent.click(deny!);
    await expect(args.onDecide).toHaveBeenNthCalledWith(1, true);
    await expect(args.onDecide).toHaveBeenNthCalledWith(2, false);
  },
};
