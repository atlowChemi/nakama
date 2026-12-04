import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { Item, QueuedPrompt, SessionSummary } from '../../bindings';
import { fakeBackend } from '../../test-utils/backend';
import { summary } from '../home/fixtures';
import SessionComposer from './SessionComposer.vue';

const LIVE = summary('s1', { process: { pid: 4242, liveness: 'running' } });

interface Args {
  session: SessionSummary;
  items: readonly Item[];
  queued: readonly QueuedPrompt[];
  loaded: boolean;
  unreadable: boolean;
}

function field(canvas: HTMLElement): HTMLTextAreaElement {
  const found = canvas.querySelector<HTMLTextAreaElement>('[data-test="composer-field"]');
  if (!found) throw new Error('no field');
  return found;
}

/**
 * The conversation's composer (RPL-4): it sends a message to the session as one from another
 * session, and lists what it sent until the conversation shows it, each with its delivery state.
 * When the session cannot be messaged, it says why.
 */
const meta = {
  title: 'Screens/Agents/SessionComposer',
  component: SessionComposer,
  args: { session: LIVE, items: [], queued: [], loaded: true, unreadable: false },
  beforeEach: () => fakeBackend(),
  render: (args: Args) => ({
    setup: () => () => h('div', { style: { maxWidth: '760px' } }, [h(SessionComposer, args)]),
  }),
} satisfies Meta<typeof SessionComposer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A running session: write and send. */
export const Ready: Story = {
  play: async ({ canvasElement }) => {
    await expect(field(canvasElement)).toHaveAccessibleName('Message this session');
  },
};

/** A message sent, and not in the conversation yet: Sent, marked as Nakama's. */
export const Sent: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(field(canvasElement));
    await userEvent.keyboard('Run the tests again{Enter}');
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-test="composer-delivery"]')).toHaveTextContent(
        'Sent',
      ),
    );
    await expect(canvasElement.querySelector('[data-test="composer-pending"]')).toHaveTextContent(
      'Sent from Nakama',
    );
    await expect(field(canvasElement).value).toBe('');
  },
};

/** A message sent before the conversation was opened, never seen: Not delivered. */
export const NotDelivered: Story = {
  beforeEach: () =>
    fakeBackend({ sentBefore: [{ text: 'Are you still there?', at_ms: Date.now() - 6 * 60_000 }] }),
  play: async ({ canvasElement }) => {
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-test="composer-delivery"]')).toHaveTextContent(
        'Not delivered',
      ),
    );
  },
};

/** The transcript cannot be read: a message's delivery cannot be checked. */
export const Unreadable: Story = {
  args: { unreadable: true },
  beforeEach: () =>
    fakeBackend({ sentBefore: [{ text: 'Run the tests again', at_ms: Date.now() - 60_000 }] }),
  play: async ({ canvasElement }) => {
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-test="composer-delivery"]')).toHaveTextContent(
        'can’t be checked',
      ),
    );
  },
};

/** The session's inbox is gone (AC-5): Messaging unavailable, with the reason. */
export const SocketMissing: Story = {
  beforeEach: () => fakeBackend({ messagingError: { kind: 'socket_missing' } }),
  play: async ({ canvasElement }) => {
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-test="composer-unavailable"]')).toHaveTextContent(
        'Messaging unavailable',
      ),
    );
  },
};

/** A session whose process is not known to run is not messaged. */
export const NotRunning: Story = {
  args: { session: summary('s1', { process: null }) },
  play: async ({ canvasElement }) => {
    await expect(
      canvasElement.querySelector('[data-test="composer-unavailable"]'),
    ).toHaveTextContent('The session is not running.');
  },
};

/** The session waits on Claude Code's own question: a message arrives after it. */
export const WaitingOnQuestion: Story = {
  args: {
    session: summary('s1', {
      process: { pid: 4242, liveness: 'running' },
      status: 'needs_you',
      attentions: [
        {
          request: {
            type: 'question',
            origin: 'ask_user_question',
            question: 'Which runtime?',
            options: [{ label: 'Node' }, { label: 'Bun' }],
            multi_select: false,
          },
          since: 1,
          agent_id: null,
          mcp_server: null,
        },
      ],
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('[data-test="composer-note"]')).toHaveTextContent(
      'waiting on a question',
    );
  },
};
