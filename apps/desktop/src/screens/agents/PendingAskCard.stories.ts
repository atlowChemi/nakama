import { outside } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h } from 'vue';

import type { Attention, AttentionRequest } from '../../bindings';
import { liveSessions } from '../../test-utils/backend';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import { type PendingAsk, pendingAsks } from './pending';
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
  return pendingAsks(session!)[0]!;
}

/** Nothing in the card spills past it, at the story's width. */
async function fitsTheCard(canvas: HTMLElement): Promise<void> {
  const card = canvas.querySelector('[data-test="pending-ask"]');
  if (!card) throw new Error('no card');
  await expect(outside(card, [...card.querySelectorAll('p, h3, pre, button')])).toEqual([]);
  await expect(card.scrollWidth).toBeLessThanOrEqual(card.clientWidth);
}

/** The card's buttons and its note, as shown now. */
function parts(canvas: HTMLElement): { buttons: HTMLElement[]; note: HTMLElement | null } {
  return {
    buttons: [...canvas.querySelectorAll<HTMLElement>('[data-test="pending-ask-action"]')],
    note: canvas.querySelector<HTMLElement>('[data-test="pending-ask-note"]'),
  };
}

/** Every button points to the note, so its explanation is read with it. */
async function describedByNote(canvas: HTMLElement): Promise<void> {
  const { buttons, note } = parts(canvas);
  await expect(note?.getAttribute('role')).toBe('status');
  for (const button of buttons) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- one assertion per button
    await expect(button.getAttribute('aria-describedby')?.split(' ')).toContain(note?.id);
  }
}

/** Q31: every button is at least 44 px wide. */
async function wideEnough(canvas: HTMLElement): Promise<void> {
  for (const button of parts(canvas).buttons) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- one assertion per button
    await expect(button.getBoundingClientRect().width).toBeGreaterThanOrEqual(44);
  }
}

const END_OF_TURN = ask({
  type: 'question',
  origin: 'end_of_turn',
  question: 'Want me to commit this?',
  options: [{ label: 'Commit' }, { label: 'Not yet', description: 'Keep the changes staged' }],
});

/**
 * What the open session waits on, after its conversation (PRD 08 FR-5, CNV-5): Home's card for
 * the wait, headed by who asks, answered in place as on Home (PRD 09 FR-6, FR-14): Allow once and
 * Deny on a permission Nakama holds (RPL-2b), and an end-of-turn question's options (RPL-5).
 */
const meta = {
  title: 'Screens/Agents/PendingAskCard',
  component: PendingAskCard,
  args: {
    ask: ask({ type: 'permission', tool_name: 'Bash', summary: 'cargo add serde' }),
    asker: 'Claude is asking',
    launcher: 'Terminal',
    reply: { state: 'held', id: 'request-1' },
    onDecide: fn(),
    onAnswer: fn(),
    onAnswerInWords: fn(),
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

/** Nakama holds the request: Allow once and Deny answer it, and the session asks too (FR-4). */
export const Permission: Story = {
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    await describedByNote(canvasElement);
    await wideEnough(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await expect(buttons.map((button) => button.textContent?.trim())).toEqual([
      'Allow once',
      'Deny',
    ]);
    await expect(note?.textContent?.trim()).toBe('Also asking in the session');
    await userEvent.click(buttons[0]!);
    await userEvent.click(buttons[1]!);
    await expect(args.onDecide).toHaveBeenNthCalledWith(1, 'allow');
    await expect(args.onDecide).toHaveBeenNthCalledWith(2, 'deny');
  },
};

/** Nakama does not hold it: no buttons, and the note says where to answer. */
export const PermissionInSession: Story = {
  args: { reply: { state: 'session' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await expect(buttons).toHaveLength(0);
    await expect(note?.textContent?.trim()).toBe(
      'Answer in Terminal. Nakama is not holding this request.',
    );
  },
};

/** A choice is on its way: both buttons wait, and a second click sends nothing. */
export const PermissionSending: Story = {
  args: { reply: { state: 'sending', id: 'request-1', choice: 'allow' } },
  play: async ({ canvasElement, args }) => {
    const { buttons } = parts(canvasElement);
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual([
      'true',
      'true',
    ]);
    await userEvent.click(buttons[1]!);
    await expect(args.onDecide).not.toHaveBeenCalled();
  },
};

/** Allowed here: the buttons stay, inert, so focus on one is not lost; the note says so. */
export const PermissionDecided: Story = {
  args: { reply: { state: 'decided', choice: 'allow' } },
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    await describedByNote(canvasElement);
    const { buttons, note } = parts(canvasElement);
    buttons[0]!.focus();
    await userEvent.click(buttons[0]!);
    await expect(args.onDecide).not.toHaveBeenCalled();
    await expect(document.activeElement).toBe(buttons[0]);
    await expect(
      canvasElement.querySelector('[data-test="pending-ask-decided"]')?.textContent?.trim(),
    ).toBe('Allowed');
    await expect(note?.textContent?.trim()).toBe('Allowed. Sent to the session.');
  },
};

/** Sending failed: the buttons stay to try again. */
export const PermissionFailed: Story = {
  args: { reply: { state: 'failed', id: 'request-1', failure: 'failed' } },
  play: async ({ canvasElement, args }) => {
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe(
      'Could not send your answer. Try again, or answer in Terminal.',
    );
    await userEvent.click(buttons[0]!);
    await expect(args.onDecide).toHaveBeenCalledWith('allow');
  },
};

/** The session answered first: the buttons stay, inert. */
export const PermissionAnsweredInSession: Story = {
  args: { reply: { state: 'failed', id: 'request-1', failure: 'not_pending' } },
  play: async ({ canvasElement, args }) => {
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe('Already answered in the session.');
    await userEvent.click(buttons[0]!);
    await expect(args.onDecide).not.toHaveBeenCalled();
  },
};

/** An end-of-turn question: its options send the picked one as a message (RPL-5). */
export const EndOfTurnQuestion: Story = {
  args: { ask: END_OF_TURN, answer: { state: 'options', held: null } },
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    await describedByNote(canvasElement);
    await wideEnough(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe('Sends your choice to the session as a message.');
    await expect(buttons[0]?.classList.contains('btn-primary')).toBe(true);
    await userEvent.click(buttons[1]!);
    await expect(args.onAnswer).toHaveBeenCalledWith('Not yet');
    // Never Allow or Deny on a question.
    await expect(canvasElement.querySelector('[data-choice]')).toBeNull();
  },
};

/** An option is on its way: the options wait. */
export const EndOfTurnSending: Story = {
  args: { ask: END_OF_TURN, answer: { state: 'sending', option: 'Commit' } },
  play: async ({ canvasElement, args }) => {
    const { buttons } = parts(canvasElement);
    await userEvent.click(buttons[0]!);
    await expect(args.onAnswer).not.toHaveBeenCalled();
  },
};

/** Sent: the options stay, inert, with what was sent beside them. */
export const EndOfTurnSent: Story = {
  args: { ask: END_OF_TURN, answer: { state: 'sent', option: 'Commit' } },
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await userEvent.click(buttons[0]!);
    await expect(args.onAnswer).not.toHaveBeenCalled();
    await expect(
      canvasElement.querySelector('[data-test="pending-ask-decided"]')?.textContent?.trim(),
    ).toBe('Sent “Commit”');
    await expect(note?.textContent?.trim()).toBe('Sent “Commit”. Sent to the session.');
  },
};

/** Nakama cannot message the session: the options stay, inert, and the note says so. */
export const EndOfTurnCannotMessage: Story = {
  args: { ask: END_OF_TURN, answer: { state: 'failed', failure: 'no_socket' } },
  play: async ({ canvasElement, args }) => {
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe(
      'Nakama cannot message this session. Answer in the session.',
    );
    await userEvent.click(buttons[0]!);
    await expect(args.onAnswer).not.toHaveBeenCalled();
  },
};

/**
 * Claude Code's own question (`AskUserQuestion`): answered in the session for now (FR-15, until
 * RPL-P4). Its options show, but do nothing.
 */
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
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    await describedByNote(canvasElement);
    await wideEnough(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe('Answer in the session');
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual([
      'true',
      'true',
      'true',
    ]);
    await userEvent.click(buttons[0]!);
    await expect(args.onAnswer).not.toHaveBeenCalled();
    await expect(args.onDecide).not.toHaveBeenCalled();
  },
};

/**
 * Claude Code's own question Nakama holds (Q84): its options answer the held call, the session
 * asks too, and "Other" takes the user's own words, as on Home.
 */
export const HeldQuestion: Story = {
  args: {
    ask: ask({
      type: 'question',
      origin: 'ask_user_question',
      question: 'Which name should the new module have?',
      options: [{ label: 'stream' }, { label: 'tail' }],
    }),
    answer: { state: 'options', held: 'request-q' },
  },
  play: async ({ canvasElement, args }) => {
    await fitsTheCard(canvasElement);
    await describedByNote(canvasElement);
    const { buttons, note } = parts(canvasElement);
    await expect(note?.textContent?.trim()).toBe('Also asking in the session');
    await userEvent.click(buttons[0]!);
    await expect(args.onAnswer).toHaveBeenCalledWith('stream');

    const other = canvasElement.querySelector<HTMLElement>('[data-test="pending-ask-other"]');
    await expect(other?.getAttribute('aria-expanded')).toBe('false');
    await expect(other!.getBoundingClientRect().width).toBeGreaterThanOrEqual(44);
    await userEvent.click(other!);
    const field = canvasElement.querySelector<HTMLTextAreaElement>(
      '[data-test="pending-ask-words-field"]',
    );
    await expect(document.activeElement).toBe(field);
    await userEvent.type(field!, 'Call it follow{Enter}');
    await expect(args.onAnswerInWords).toHaveBeenCalledWith('Call it follow');
    await fitsTheCard(canvasElement);
  },
};

/** A sub-agent's question that takes several options: answered in the session. */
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
  args: { ask: ask({ type: 'held_message' }) },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(canvasElement.querySelectorAll('button')).toHaveLength(0);
    await expect(canvasElement.querySelector('[data-test="pending-ask-note"]')).toBeNull();
  },
};
