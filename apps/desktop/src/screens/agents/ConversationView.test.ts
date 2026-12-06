import { clearMocks, mockIPC, mockWindows } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { h, ref } from 'vue';

import {
  type Attention,
  type ConversationChange,
  events,
  type Item,
  type OpenConversationError,
  type SentMessage,
  type SessionSummary,
} from '../../bindings';
import { summary } from '../home/fixtures';
import {
  CLEAN_STATS,
  HOSTILE_REPLY,
  imageConversation,
  openedWith,
  PICTURE_PNG,
} from './conversationFixtures';
import ConversationView from './ConversationView.vue';

/** Each command the view sent, with the conversation number or URL it named. */
let calls: { cmd: string; conversation?: number; id?: string; url?: string }[] = [];
/** `open_conversation` rejects with this while set. */
let openError: OpenConversationError | null = null;
/** The messages sent from Nakama to the session, as `sent_messages` returns them. */
let outbox: SentMessage[] = [];
/** What the window says when asked whether it is shown; null when it cannot say. */
let windowVisible: boolean | null = null;
let wrapper: VueWrapper | null = null;

const RESPONSE = { message_id: null, model: null };

function argsOf(args: unknown): Record<string, unknown> {
  return typeof args === 'object' && args !== null ? { ...args } : {};
}

beforeEach(() => {
  calls = [];
  openError = null;
  outbox = [];
  windowVisible = null;
  mockIPC(
    (cmd, raw) => {
      const args = argsOf(raw);
      const key = argsOf(args['key']);
      calls.push({
        cmd,
        conversation: typeof args['conversation'] === 'number' ? args['conversation'] : undefined,
        id: typeof key['id'] === 'string' ? key['id'] : undefined,
        url: typeof args['url'] === 'string' ? args['url'] : undefined,
      });
      if (cmd === 'open_conversation' && openError) {
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        throw openError;
      }
      if (cmd === 'sent_messages') return outbox;
      if (cmd === 'conversation_image') return { media_type: 'image/png', base64: PICTURE_PNG };
      if (cmd === 'plugin:window|is_visible') return windowVisible;
      return null;
    },
    { shouldMockEvents: true },
  );
});

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  clearMocks();
  Reflect.deleteProperty(document, 'visibilityState');
});

/** Nakama shows or hides the main window. */
async function setShown(shown: boolean): Promise<void> {
  await events.mainWindowShown.emit({ shown });
  await flushPromises();
}

/** The page goes in or out of sight, as the webview says it: another window over it, say. */
function setVisible(visible: boolean): void {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    get: () => (visible ? 'visible' : 'hidden'),
  });
  document.dispatchEvent(new Event('visibilitychange'));
}

/** The number the last `open_conversation` named. */
function opened(): number {
  const open = calls.findLast((call) => call.cmd === 'open_conversation');
  if (open?.conversation === undefined) throw new Error('nothing was opened');
  return open.conversation;
}

/** How many images the view has read. */
function imageReads(): number {
  return calls.filter((call) => call.cmd === 'conversation_image').length;
}

/** The conversation's larger view of an image. */
function viewerOf(view: VueWrapper): HTMLDialogElement {
  const viewer = view.find('[data-test="image-viewer"]').element;
  if (!(viewer instanceof HTMLDialogElement)) throw new Error('no image viewer');
  return viewer;
}

async function send(conversation: number, changes: readonly ConversationChange[]): Promise<void> {
  for (const change of changes) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- in order, as the backend sends them
    await events.conversationChanged.emit({ conversation, change });
  }
  await flushPromises();
}

async function render(session: SessionSummary = summary('s1')) {
  const current = ref(session);
  wrapper = mount(
    { render: () => h(ConversationView, { session: current.value }) },
    {
      attachTo: document.body,
    },
  );
  await flushPromises();
  return { view: wrapper, current };
}

/** A transcript question still waiting for its answer, from the call `call-<id>`. */
function pendingQuestion(id: string, text: string): Item {
  return {
    id,
    kind: 'question',
    tool_use_id: `call-${id}`,
    questions: [{ question: text, multi_select: false, options: [] }],
    outcome: { state: 'pending' },
    response: RESPONSE,
  };
}

const kinds = (view: VueWrapper) =>
  view
    .findAll<HTMLElement>('[data-test="conversation-item"]')
    .map((item) => item.attributes('data-kind'));

describe('ConversationView', () => {
  it('opens the session’s conversation and shows its items in order', async () => {
    const { view } = await render();
    expect(view.find('[data-test="conversation-reading"]').exists()).toBe(true);

    const items: Item[] = [
      { id: 'p', kind: 'prompt', text: 'Fix it', author: { type: 'human' } },
      { id: 'r', kind: 'text', text: 'On it.', response: RESPONSE },
      { id: 'i', kind: 'interrupt' },
    ];
    await send(opened(), openedWith(items));
    expect(kinds(view)).toEqual(['prompt', 'text', 'interrupt']);
    expect(view.find('[data-test="conversation-feed"]').attributes('aria-busy')).toBeUndefined();
  });

  it('shows HTML and script in a message as text (PRD 08 AC-4)', async () => {
    const { view } = await render();
    await send(
      opened(),
      openedWith([{ id: 'x', kind: 'text', text: HOSTILE_REPLY, response: RESPONSE }]),
    );
    const item = view.find('[data-test="conversation-item"]');
    expect(item.text()).toContain('<script>window.hostile = true</script>');
    expect(item.findAll('script, img, iframe')).toHaveLength(0);
    expect(item.findAll('a')).toHaveLength(0);
  });

  it('opens a message’s link outside the app', async () => {
    const { view } = await render();
    await send(
      opened(),
      openedWith([
        {
          id: 'x',
          kind: 'text',
          text: 'See [the docs](https://example.com/docs).',
          response: RESPONSE,
        },
      ]),
    );
    await view.find('a').trigger('click');
    expect(calls.filter((call) => call.cmd === 'open_link').map((call) => call.url)).toEqual([
      'https://example.com/docs',
    ]);
  });

  it('keeps a tool call open while it is updated', async () => {
    const { view } = await render();
    const running: Item = {
      id: 't',
      kind: 'tool_call',
      tool_use_id: 't',
      name: 'Bash',
      input: { command: 'pnpm test' },
      response: RESPONSE,
      status: 'running',
    };
    await send(opened(), openedWith([running]));
    const toggle = () => view.find('[data-test="tool-call"] button');
    expect(toggle().attributes('aria-expanded')).toBe('false');
    await toggle().trigger('click');
    expect(toggle().attributes('aria-expanded')).toBe('true');
    expect(view.text()).toContain('No output yet.');

    await send(opened(), [
      {
        event: 'items',
        appended: [],
        updated: [{ ...running, status: 'succeeded', output: 'all green' }],
        usage: [],
        stats: CLEAN_STATS,
      },
    ]);
    expect(toggle().attributes('aria-expanded')).toBe('true');
    expect(view.find('[data-test="tool-call"]').text()).toContain('all green');
  });

  it('shows a tool call’s input and JSON result pretty-printed once it is expanded', async () => {
    const { view } = await render();
    const call: Item = {
      id: 'm',
      kind: 'tool_call',
      tool_use_id: 'm',
      name: 'SendMessage',
      input: { to: 'reviewer', message: 'The fix is ready.' },
      response: RESPONSE,
      status: 'succeeded',
      output: '{"success":true,"delivered_to":"reviewer"}',
    };
    const bash: Item = {
      id: 'b',
      kind: 'tool_call',
      tool_use_id: 'b',
      name: 'Bash',
      input: { command: 'pnpm test', description: 'Run the tests' },
      response: RESPONSE,
      status: 'succeeded',
      output: '{"not":"shown as JSON?"} trailing words',
    };
    await send(opened(), openedWith([call, bash]));
    const rows = () => view.findAll('[data-test="tool-call"]');
    expect(rows()[0]!.find('[data-test="tool-call-input"]').exists()).toBe(false);

    await rows()[0]!.find('button').trigger('click');
    const sent = rows()[0]!;
    expect(sent.find('[data-test="tool-call-input"]').text()).toBe(
      '{\n  "to": "reviewer",\n  "message": "The fix is ready."\n}',
    );
    const output = sent.find('[data-test="tool-call-output"]');
    expect(output.attributes('data-json')).toBe('true');
    expect(output.text()).toBe('{\n  "success": true,\n  "delivered_to": "reviewer"\n}');

    // A command shows no input block, and output that is not JSON stays as it came.
    await rows()[1]!.find('button').trigger('click');
    const ran = rows()[1]!;
    expect(ran.find('[data-test="tool-call-input"]').exists()).toBe(false);
    expect(ran.find('[data-test="tool-call-output"]').attributes('data-json')).toBeUndefined();
    expect(ran.find('[data-test="tool-call-output"]').text()).toBe(
      '{"not":"shown as JSON?"} trailing words',
    );
  });

  it('closes the old conversation when another session opens, and ignores its late events', async () => {
    const { view, current } = await render(summary('s1'));
    const first = opened();
    current.value = summary('s2');
    await flushPromises();
    const second = opened();
    expect(second).not.toBe(first);
    expect(
      calls.some((call) => call.cmd === 'close_conversation' && call.conversation === first),
    ).toBe(true);
    expect(calls.findLast((call) => call.cmd === 'open_conversation')?.id).toBe('s2');

    await send(first, openedWith([{ id: 'old', kind: 'notice', text: 'from s1' }]));
    expect(view.text()).not.toContain('from s1');
    await send(second, openedWith([{ id: 'new', kind: 'notice', text: 'from s2' }]));
    expect(view.text()).toContain('from s2');
  });

  it('closes the conversation when it goes', async () => {
    await render();
    const number = opened();
    wrapper?.unmount();
    wrapper = null;
    expect(calls.at(-1)).toMatchObject({ cmd: 'close_conversation', conversation: number });
  });

  it('says when the transcript is gone, and keeps what was read before (PRD 08 FR-8)', async () => {
    const { view } = await render();
    await send(opened(), [{ event: 'reset' }, { event: 'unavailable', reason: 'missing' }]);
    expect(view.find('[data-test="conversation-block"]').text()).toContain(
      'The transcript is gone',
    );

    await send(opened(), openedWith([{ id: 'n', kind: 'notice', text: 'kept' }]));
    await send(opened(), [{ event: 'unavailable', reason: 'unreadable' }]);
    expect(view.find('[data-test="conversation-stale"]').exists()).toBe(true);
    expect(view.text()).toContain('kept');
  });

  it('says why it could not open', async () => {
    openError = { kind: 'no_transcript' };
    const { view } = await render();
    expect(view.find('[data-test="conversation-block"]').text()).toContain('No transcript yet');
  });

  it('tells a transcript it does not read from none', async () => {
    openError = { kind: 'no_transcript' };
    const { view } = await render(summary('s1', { transcript_path: 'relative/s1.jsonl' }));
    expect(view.find('[data-test="conversation-block"]').text()).toContain(
      'The agent named a transcript Nakama does not read',
    );
  });

  it('takes an empty transcript path for none', async () => {
    openError = { kind: 'no_transcript' };
    for (const path of ['', '  ']) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- one view at a time
      const { view } = await render(summary('s1', { transcript_path: path }));
      expect(view.find('[data-test="conversation-block"]').text()).toContain('No transcript yet');
      wrapper?.unmount();
      wrapper = null;
    }
  });

  it('says when the session is gone', async () => {
    openError = { kind: 'no_session' };
    const { view } = await render();
    expect(view.find('[data-test="conversation-block"]').text()).toContain('The session is gone');
  });

  it('closes while Nakama hides the window, and reads again once it shows', async () => {
    const { view } = await render();
    const first = opened();
    await send(first, openedWith([{ id: 'n', kind: 'notice', text: 'before' }]));

    await setShown(false);
    expect(calls.at(-1)).toMatchObject({ cmd: 'close_conversation', conversation: first });
    const count = calls.length;
    await send(first, openedWith([{ id: 'late', kind: 'notice', text: 'while hidden' }]));
    expect(view.text()).not.toContain('while hidden');
    expect(calls).toHaveLength(count);

    await setShown(true);
    const second = opened();
    expect(second).not.toBe(first);
    await send(second, openedWith([{ id: 'n', kind: 'notice', text: 'again' }]));
    expect(view.text()).toContain('again');
  });

  it('keeps the reader in place when the same conversation opens again', async () => {
    const { view } = await render();
    await send(opened(), openedWith([{ id: 'n', kind: 'notice', text: 'before' }]));
    const feed = view.find('[data-test="conversation-feed"]').element;

    await setShown(false);
    await setShown(true);
    // Read again in the background: what was read stays, with no "Reading" in its place.
    const [reset, items, meta, loaded] = openedWith([
      { id: 'n', kind: 'notice', text: 'before' },
      { id: 'm', kind: 'notice', text: 'written while hidden' },
    ]);
    await send(opened(), [reset!, items!, meta!]);
    expect(view.text()).toContain('before');
    expect(view.text()).not.toContain('written while hidden');
    expect(view.find('[data-test="conversation-reading"]').exists()).toBe(false);

    await send(opened(), [loaded!]);
    expect(view.text()).toContain('written while hidden');
    expect(view.find('[data-test="conversation-feed"]').element).toBe(feed);
  });

  it('starts again at the bottom when the transcript was rewritten while hidden', async () => {
    const { view } = await render();
    await send(opened(), openedWith([{ id: 'n', kind: 'notice', text: 'before' }]));
    const feed = view.find('[data-test="conversation-feed"]').element;

    await setShown(false);
    await setShown(true);
    await send(opened(), openedWith([{ id: 'x', kind: 'notice', text: 'rewritten' }]));
    expect(view.text()).toContain('rewritten');
    expect(view.text()).not.toContain('before');
    expect(view.find('[data-test="conversation-feed"]').element).not.toBe(feed);
  });

  it('reads nothing when it mounts in a hidden window, until the window shows', async () => {
    mockWindows('main');
    windowVisible = false;
    await render();
    // The window says it is hidden before the conversation is opened.
    expect(calls.some((call) => call.cmd === 'open_conversation')).toBe(false);

    await setShown(true);
    expect(calls.at(-1)?.cmd).toBe('open_conversation');
  });

  it('keeps reading while the page is only out of sight', async () => {
    await render();
    const number = opened();
    setVisible(false);
    await flushPromises();
    expect(calls.some((call) => call.cmd === 'close_conversation')).toBe(false);
    setVisible(true);
    await flushPromises();
    expect(opened()).toBe(number);
  });

  it('closes the conversation when the page goes', async () => {
    await render();
    const number = opened();
    window.dispatchEvent(new Event('pagehide'));
    await flushPromises();
    expect(calls.at(-1)).toMatchObject({ cmd: 'close_conversation', conversation: number });
  });

  it('shows the composer a message sent from here once the conversation has it', async () => {
    outbox = [{ text: 'Run the tests', at_ms: Date.now() }];
    const { view } = await render(summary('s1', { process: { pid: 4242, liveness: 'running' } }));
    await send(opened(), openedWith([]));
    expect(view.findAll('[data-test="composer-delivery"]').map((line) => line.text())).toEqual([
      'Sent',
    ]);

    // Read in place by the feed, it still reaches the composer.
    await send(opened(), [
      {
        event: 'items',
        appended: [
          {
            id: 'p1',
            at_ms: Date.now(),
            kind: 'prompt',
            text: 'Run the tests',
            author: { type: 'inbox', sent_from_nakama: true, sent_at_ms: Date.now() },
          },
        ],
        updated: [],
        usage: [],
        stats: CLEAN_STATS,
      },
    ]);
    expect(view.find('[data-test="composer-pending"]').exists()).toBe(false);
  });

  it('asks a pending question once: at the end, while the session waits on it (CNV-5)', async () => {
    const asked = summary('s1', {
      status: 'needs_you',
      attention: {
        request: {
          type: 'question',
          origin: 'ask_user_question',
          question: 'Which name?',
          options: [{ label: 'Short' }],
        },
        since: 1,
        agent_id: null,
        mcp_server: null,
      },
    });
    const { view, current } = await render(asked);
    const question: Item = {
      id: 'q',
      kind: 'question',
      tool_use_id: 't',
      questions: [{ question: 'Which name?', multi_select: false, options: ['Short'] }],
      outcome: { state: 'pending' },
      response: RESPONSE,
    };
    await send(opened(), openedWith([question]));
    expect(view.find('[data-test="question-asked-below"]').exists()).toBe(true);
    expect(view.find('[data-test="pending-ask"]').attributes('data-kind')).toBe('question');

    // The wait resolves: the transcript's own card shows the question again.
    current.value = summary('s1');
    await flushPromises();
    expect(view.find('[data-test="pending-ask"]').exists()).toBe(false);
    expect(view.find('[data-test="question-asked-below"]').exists()).toBe(false);
    expect(view.text()).toContain('Which name?');
  });

  it('keeps the card of an older question that never got a result', async () => {
    const asked = summary('s1', {
      status: 'needs_you',
      attention: {
        request: { type: 'question', origin: 'ask_user_question', question: 'Now?' },
        since: 1,
        agent_id: null,
        mcp_server: null,
        tool_use_id: 'call-now',
      },
    });
    const { view } = await render(asked);
    await send(
      opened(),
      openedWith([pendingQuestion('old', 'Before?'), pendingQuestion('now', 'Now?')]),
    );
    expect(view.findAll('[data-test="question-asked-below"]')).toHaveLength(1);
    expect(view.text()).toContain('Before?');
  });

  it('says where to answer a question that has no options', async () => {
    const { view } = await render(
      summary('s1', {
        status: 'needs_you',
        launcher: { kind: 'terminal', name: 'Ghostty' },
        attention: {
          request: { type: 'question', origin: 'end_of_turn', question: 'Anything else?' },
          since: 1,
          agent_id: null,
          mcp_server: null,
        },
      }),
    );
    expect(view.find('[data-test="pending-ask-action"]').exists()).toBe(false);
    expect(view.find('[data-test="pending-ask-note"]').text()).toMatch(/^Answer in Ghostty/);
  });

  it('says what was picked, on which wait, once its buttons answer', async () => {
    const waitOn: Attention = {
      request: {
        type: 'question',
        origin: 'end_of_turn',
        question: 'Ship it?',
        options: [{ label: 'Yes' }, { label: 'No' }],
      },
      since: 1,
      agent_id: null,
      mcp_server: null,
    };
    const session = summary('s1', { status: 'needs_you', attention: waitOn });
    wrapper = mount(ConversationView, {
      props: { session, answerable: true },
      attachTo: document.body,
    });
    await flushPromises();
    await wrapper.find('[data-test="pending-ask-action"]').trigger('click');
    const picked = wrapper.emitted<[{ kind: string }, string[]]>('pick');
    expect(picked).toHaveLength(1);
    expect(picked?.[0]?.[0].kind).toBe('question');
    expect(picked?.[0]?.[1]).toEqual(['Yes']);
    expect(wrapper.find('[data-test="pending-ask-note"]').exists()).toBe(false);
  });

  it('shows a held message with no buttons (Q86)', async () => {
    const { view } = await render(
      summary('s1', {
        status: 'needs_you',
        attention: {
          request: { type: 'held_message' },
          since: 1,
          agent_id: null,
          mcp_server: null,
        },
      }),
    );
    const card = view.find('[data-test="pending-ask"]');
    expect(card.attributes('data-kind')).toBe('held_message');
    expect(card.find('[data-test="pending-ask-held"]').text()).toBe(
      'A message from another session needs your approval in the session',
    );
    expect(card.findAll('button')).toHaveLength(0);
  });

  it('says when nothing was said yet', async () => {
    const { view } = await render();
    await send(opened(), openedWith([]));
    expect(view.find('[data-test="conversation-block"]').text()).toContain('Nothing said yet');
  });
  it('reads its images again after the transcript is reset (CNV-8)', async () => {
    await render();
    await send(opened(), openedWith(imageConversation()));
    // The prompt's two images with a place; the tool's shows once it is expanded.
    expect(imageReads()).toBe(2);
    // Read again under the same ids: another image may now be at the same place.
    await send(opened(), openedWith(imageConversation()));
    expect(imageReads()).toBe(4);
  });

  it('keeps its images when the same conversation opens again, not when it was rewritten', async () => {
    await render();
    await send(opened(), openedWith(imageConversation()));
    await setShown(false);
    await setShown(true);
    await send(opened(), openedWith(imageConversation()));
    expect(imageReads()).toBe(2);

    await setShown(false);
    await setShown(true);
    const [prompt] = imageConversation();
    await send(opened(), openedWith([{ id: 'x', kind: 'notice', text: 'rewritten' }, prompt!]));
    expect(imageReads()).toBe(4);
  });

  it('shows an image larger outside the feed, and gives focus back (CNV-8)', async () => {
    const { view } = await render();
    await send(opened(), openedWith(imageConversation()));
    const tile = view.find('[data-test="prompt-images"] [data-test="image-tile"]');
    const viewer = viewerOf(view);
    expect(viewer.closest('[data-test="conversation-feed"]')).toBeNull();

    await tile.trigger('click');
    await flushPromises();
    expect(viewer.open).toBe(true);
    expect(viewer.querySelector('img')?.getAttribute('src')).toBe(
      `data:image/png;base64,${PICTURE_PNG}`,
    );
    viewer.close();
    await flushPromises();
    expect(document.activeElement).toBe(tile.element);

    // Open while the feed reads the transcript again: the row goes, the view stays.
    await tile.trigger('click');
    await flushPromises();
    await send(opened(), [{ event: 'reset' }]);
    expect(view.find('[data-test="prompt-images"]').exists()).toBe(false);
    expect(viewer.open).toBe(true);
    viewer.close();
    await flushPromises();
    // Its thumbnail is gone: focus goes to the feed, else the conversation.
    const root = view.find('[data-test="conversation"]').element;
    const feed = root.querySelector('[data-test="conversation-feed"] [tabindex="0"]') ?? root;
    expect(document.activeElement).toBe(feed);
  });

  it('closes the larger view when another session opens, with focus on the feed', async () => {
    const { view, current } = await render();
    await send(opened(), openedWith(imageConversation()));
    await view.find('[data-test="prompt-images"] [data-test="image-tile"]').trigger('click');
    await flushPromises();
    const viewer = viewerOf(view);
    expect(viewer.open).toBe(true);
    current.value = summary('s2');
    await flushPromises();
    expect(viewer.open).toBe(false);
    // Not left on the page's body: on the new session's feed, else its conversation.
    const root = view.find('[data-test="conversation"]').element;
    const feed = root.querySelector('[data-test="conversation-feed"] [tabindex="0"]') ?? root;
    expect(document.activeElement).toBe(feed);
  });
});
