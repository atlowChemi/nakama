import { LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { Attention, SessionSummary } from '../../bindings';
import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import {
  conversationFixture,
  HOSTILE_REPLY,
  imageConversation,
  imageData,
  longConversation,
} from './conversationFixtures';
import ConversationView from './ConversationView.vue';

const SESSION = summary('s1', { transcript_path: '/Users/dev/.claude/projects/s1.jsonl' });

function feed(canvas: HTMLElement): HTMLElement {
  const found = canvas.querySelector<HTMLElement>('[data-test="conversation-feed"] [tabindex="0"]');
  if (!found) throw new Error('no feed');
  return found;
}

/** The kinds of the items rendered now, top to bottom. */
function kinds(canvas: HTMLElement): string[] {
  return [...canvas.querySelectorAll<HTMLElement>('[data-test="conversation-item"]')].map(
    (item) => item.dataset['kind'] ?? '',
  );
}

/** Whether `part` appears in `whole` in order, without gaps. */
function runOf(part: readonly string[], whole: readonly string[]): boolean {
  return whole.some((_, start) => part.every((kind, offset) => whole[start + offset] === kind));
}

/**
 * The open session's conversation (PRD 08 FR-5 to FR-8): every item kind as @nakama/ui draws it,
 * in a feed that follows the bottom while new items arrive.
 */
const meta = {
  title: 'Screens/Agents/ConversationView',
  component: ConversationView,
  args: { session: SESSION },
  beforeEach: () => fakeBackend({ conversations: { 'claude-code:s1': conversationFixture() } }),
  render: (args: { session: SessionSummary }) => ({
    setup: () => () =>
      h(
        'div',
        { style: { display: 'flex', flexDirection: 'column', height: '640px', maxWidth: '760px' } },
        [h(ConversationView, args)],
      ),
  }),
} satisfies Meta<typeof ConversationView>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * One item of every kind. It opens at the bottom; what is rendered is always a run of the
 * conversation in order, from the top as from the bottom.
 */
export const EveryKind: Story = {
  play: async ({ canvasElement }) => {
    const all = conversationFixture().map((item) => item.kind);
    await waitFor(() => expect(kinds(canvasElement)).toContain('recap'), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(runOf(kinds(canvasElement), all)).toBe(true);
    const scroller = feed(canvasElement);
    await waitFor(() =>
      expect(scroller.scrollTop + scroller.clientHeight).toBeGreaterThanOrEqual(
        scroller.scrollHeight - 2,
      ),
    );

    scroller.scrollTop = 0;
    await waitFor(() => expect(kinds(canvasElement)[0]).toBe('prompt'));
    await expect(runOf(kinds(canvasElement), all)).toBe(true);
  },
};

/** A tool call opens and closes from the keyboard, and keeps its state. */
export const ExpandByKeyboard: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="tool-call"] button')).not.toBeNull(),
      {
        timeout: LOAD_MARGIN_MS,
      },
    );
    feed(canvasElement).scrollTop = 0;
    const toggle = () =>
      canvasElement.querySelector<HTMLButtonElement>('[data-test="tool-call"] button')!;
    await waitFor(() => expect(toggle()).not.toBeNull());
    toggle().focus();
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(toggle()).toHaveAttribute('aria-expanded', 'true'));
    await expect(canvasElement.querySelector('[data-test="tool-call"]')?.textContent).toContain(
      'reads CRLF lines',
    );
    await userEvent.keyboard(' ');
    await waitFor(() => expect(toggle()).toHaveAttribute('aria-expanded', 'false'));
  },
};

/** An agent's reply quoting a script, an image with a handler and a script link: all text (AC-4). */
export const HostileReply: Story = {
  beforeEach: () =>
    fakeBackend({
      conversations: {
        'claude-code:s1': [
          {
            id: 'x',
            kind: 'text',
            text: HOSTILE_REPLY,
            response: { message_id: null, model: null },
          },
        ],
      },
    }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(kinds(canvasElement)).toEqual(['text']), {
      timeout: LOAD_MARGIN_MS,
    });
    const item = canvasElement.querySelector('[data-test="conversation-item"]')!;
    await expect(item.textContent).toContain('<img src="x" onerror="window.hostile = true">');
    await expect(item.querySelectorAll('script, img, iframe, a')).toHaveLength(0);
    await expect('hostile' in window).toBe(false);
  },
};

/** Thousands of items: only those near the visible part are in the page. */
export const Long: Story = {
  beforeEach: () => fakeBackend({ conversations: { 'claude-code:s1': longConversation(3000) } }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain('Prompt 2999'), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(kinds(canvasElement).length).toBeLessThan(100);
  },
};

/** Still reading the transcript. */
export const Reading: Story = {
  beforeEach: () => fakeBackend({ pending: ['open_conversation'] }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(canvasElement.querySelector('[data-test="conversation-reading"]')).not.toBeNull(),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** The transcript file is gone (FR-8). */
export const TranscriptMissing: Story = {
  beforeEach: () =>
    fakeBackend({
      conversationChanges: [{ event: 'reset' }, { event: 'unavailable', reason: 'missing' }],
    }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(
          canvasElement.querySelector('[data-test="conversation-block"]')?.textContent,
        ).toContain('The transcript is gone'),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** The agent has not said where its transcript is. */
export const NoTranscript: Story = {
  args: { session: summary('s1') },
  beforeEach: () => fakeBackend({ conversationError: { kind: 'no_transcript' } }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(
          canvasElement.querySelector('[data-test="conversation-block"]')?.textContent,
        ).toContain('No transcript yet'),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** The agent named a transcript that is not a path Nakama reads. */
export const NotATranscript: Story = {
  args: { session: summary('s1', { transcript_path: 'notes/s1.txt' }) },
  beforeEach: () => fakeBackend({ conversationError: { kind: 'no_transcript' } }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(
          canvasElement.querySelector('[data-test="conversation-block"]')?.textContent,
        ).toContain('Nakama does not read'),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** Nakama no longer has the session. */
export const NoSession: Story = {
  beforeEach: () => fakeBackend({ conversationError: { kind: 'no_session' } }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(
          canvasElement.querySelector('[data-test="conversation-block"]')?.textContent,
        ).toContain('The session is gone'),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

const WAIT: Attention = {
  request: { type: 'permission', tool_name: 'Bash', summary: 'pnpm test:stories' },
  since: agoUs(90),
  agent_id: null,
  mcp_server: null,
};

/** The session waits on a permission: its card follows the conversation (CNV-5). */
export const Waiting: Story = {
  args: {
    session: liveSessions(
      [{ ...SESSION, status: 'needs_you', attention: WAIT, attentions: [WAIT] }],
      NOW_MS,
    )[0]!,
  },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(kinds(canvasElement).length).toBeGreaterThan(0), {
      timeout: LOAD_MARGIN_MS,
    });
    const card = canvasElement.querySelector('[data-test="pending-ask"]');
    await expect(card?.getAttribute('data-kind')).toBe('permission');
    // After the feed, not in it.
    const list = canvasElement.querySelector('[data-test="conversation-feed"]');
    await expect(list?.contains(card ?? null)).toBe(false);
    await expect(
      card && list ? list.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING : 0,
    ).toBeTruthy();
  },
};

const SUB_AGENT_WAIT: Attention = {
  request: { type: 'permission', tool_name: 'Edit', summary: 'src/lib.rs' },
  since: agoUs(120),
  agent_id: 'agent-1',
  mcp_server: null,
};

const END_OF_TURN: Attention = {
  request: {
    type: 'question',
    origin: 'end_of_turn',
    question: 'Want me to commit this?',
    options: [{ label: 'Commit' }, { label: 'Not yet' }],
  },
  since: agoUs(30),
  agent_id: null,
  mcp_server: null,
};

const ANSWERING = liveSessions(
  [
    {
      ...SESSION,
      status: 'needs_you',
      process: { pid: 4242, liveness: 'running' },
      attention: SUB_AGENT_WAIT,
      attentions: [SUB_AGENT_WAIT, END_OF_TURN],
    },
  ],
  NOW_MS,
)[0]!;

/** A pending card's buttons. */
function actions(card: HTMLElement | undefined): HTMLElement[] {
  return [...(card?.querySelectorAll<HTMLElement>('[data-test="pending-ask-action"]') ?? [])];
}

/** What a pending card says was chosen or sent, beside its buttons. */
function decided(card: HTMLElement | undefined): string | undefined {
  return card?.querySelector('[data-test="pending-ask-decided"]')?.textContent?.trim();
}

/** The options `answer_question` sent in the story that answers in place. */
const answers: string[] = [];

/**
 * The waits answered in place (RPL-2b, RPL-5): Allow once on a sub-agent's permission Nakama
 * holds, and an option of the main agent's end-of-turn question, sent as a message. The buttons
 * stay, inert, with what was chosen beside them, so focus stays where it was.
 */
export const AnswerInPlace: Story = {
  args: { session: ANSWERING },
  beforeEach: () => {
    answers.length = 0;
    const [wait] = ANSWERING.attentions;
    return fakeBackend({
      conversations: { 'claude-code:s1': conversationFixture() },
      answers,
      pendingPermissions: [
        {
          id: 'request-1',
          session: ANSWERING.key,
          agent_id: wait!.agent_id,
          tool_name: 'Edit',
          asked: wait!.since,
          wait: wait!.since,
        },
      ],
    });
  },
  play: async ({ canvasElement }) => {
    const cards = () => [
      ...canvasElement.querySelectorAll<HTMLElement>('[data-test="pending-ask"]'),
    ];
    await waitFor(() => expect(actions(cards()[0])[0]?.hasAttribute('aria-disabled')).toBe(false), {
      timeout: LOAD_MARGIN_MS,
    });
    const [permission, question] = cards();
    await expect(permission?.getAttribute('data-kind')).toBe('permission');
    await expect(question?.getAttribute('data-kind')).toBe('question');

    const [allow] = actions(permission);
    await userEvent.click(allow!);
    await waitFor(() => expect(decided(permission)).toBe('Allowed'));
    await expect(document.activeElement).toBe(allow);
    await expect(actions(permission).map((button) => button.getAttribute('aria-disabled'))).toEqual(
      ['true', 'true'],
    );

    const [commit] = actions(question);
    await userEvent.click(commit!);
    await waitFor(() => expect(decided(question)).toBe('Sent “Commit”'));
    await expect(answers).toEqual(['Commit']);
    await expect(document.activeElement).toBe(commit);
    await expect(
      question?.querySelector('[data-test="pending-ask-note"]')?.getAttribute('role'),
    ).toBe('status');
    // Never Allow or Deny on a question.
    await expect(question?.querySelector('[data-choice]')).toBeNull();
  },
};

/** Opened, and nothing said yet. */
export const Empty: Story = {
  beforeEach: () => fakeBackend(),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(
          canvasElement.querySelector('[data-test="conversation-block"]')?.textContent,
        ).toContain('Nothing said yet'),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/**
 * Pasted images and a tool's screenshot (CNV-8): a thumbnail for each image that can be shown,
 * read when it shows; a note for one gone from the transcript, one of a type never shown, one
 * over the size limit, one whose bytes are not its type's and one with too many pixels. The
 * screenshot shows once its call is expanded. A thumbnail opens the conversation's one larger
 * view, outside the feed, which Escape closes.
 */
export const Images: Story = {
  beforeEach: () =>
    fakeBackend({
      conversations: { 'claude-code:s1': imageConversation() },
      images: imageData(),
    }),
  play: async ({ canvasElement }) => {
    const prompt = await waitFor(
      () => {
        const found = canvasElement.querySelector<HTMLElement>('[data-test="prompt-images"]');
        if (!found) throw new Error('no prompt images');
        return found;
      },
      { timeout: LOAD_MARGIN_MS },
    );
    await waitFor(() =>
      expect(prompt.querySelectorAll('[data-test="image-tile"]')).toHaveLength(1),
    );
    await waitFor(() => expect(prompt.textContent).toContain('No longer in the transcript'));
    await expect(prompt.textContent).toContain('Not shown: not a PNG, JPEG, GIF or WebP');
    await expect(prompt.textContent).toContain('Not shown: 14 MB, over the 10 MB limit');
    await expect(prompt.textContent).toContain('Not shown: its data is not a PNG');
    await expect(prompt.textContent).toContain(
      'Not shown: 30,000 × 30,000 px, over the size limit',
    );
    const tile = prompt.querySelector<HTMLButtonElement>('[data-test="image-tile"]');
    await expect(tile?.querySelector('img')?.getAttribute('src')).toMatch(
      /^data:image\/png;base64,/,
    );

    // Opened from the keyboard, closed with Escape.
    tile?.focus();
    await userEvent.keyboard('{Enter}');
    const viewer = canvasElement.querySelector<HTMLDialogElement>('[data-test="image-viewer"]');
    await expect(viewer?.closest('[data-test="conversation-feed"]')).toBeNull();
    await waitFor(() => expect(viewer?.open).toBe(true));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer?.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(tile));

    // The tool's screenshot shows once its call is expanded.
    await expect(canvasElement.querySelector('[data-test="tool-images"]')).toBeNull();
    const call = canvasElement.querySelector<HTMLButtonElement>(
      '[data-kind="tool_call"] button[aria-expanded]',
    );
    await userEvent.click(call ?? canvasElement);
    await waitFor(() =>
      expect(
        canvasElement.querySelectorAll('[data-test="tool-images"] [data-test="image-tile"]'),
      ).toHaveLength(1),
    );
  },
};
