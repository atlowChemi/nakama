import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { type DOMWrapper, flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';

import {
  type Attention,
  events,
  type PendingPermission,
  type SessionSummary,
} from '../../bindings';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import NeedsSection from './NeedsSection.vue';
import { HOLD_MAX_MS } from './useExpiryHold';

let listed: SessionSummary[] = [];
/** The permission requests Nakama holds (RPL-2). */
let pending: PendingPermission[] = [];
/** Every `decide_permission` call, and how the next one answers. */
let decided: unknown[] = [];
let decideAnswer: () => unknown = () => null;
/** Every `answer_question` call, and how the next one answers (RPL-5). */
let answered: unknown[] = [];
let answerAnswer: () => unknown = () => null;
let wrapper: VueWrapper | null = null;

function mockBackend(): void {
  mockIPC(
    (cmd, args) => {
      if (cmd === 'list_sessions') return listed;
      if (cmd === 'plugin:path|resolve_directory') return HOME;
      if (cmd === 'list_pending_permissions') return { pending, decided: [] };
      if (cmd === 'decide_permission') {
        decided.push(args);
        return decideAnswer();
      }
      if (cmd === 'answer_question') {
        answered.push(args);
        return answerAnswer();
      }
      if (cmd === 'answer_held_question') {
        answered.push({ held: args });
        return answerAnswer();
      }
      if (cmd === 'answer_held_question_in_words') {
        answered.push({ words: args });
        return answerAnswer();
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
}

/** The fixture's permission, held by Nakama. */
function heldPermission(): PendingPermission {
  const session = listed.find((candidate) => candidate.key.id === 'a-perm')!;
  return {
    id: 'attention-perm',
    session: session.key,
    agent_id: null,
    tool_name: 'Bash',
    asked: session.attentions[0]?.since ?? session.attention!.since,
    wait: session.attentions[0]?.since ?? session.attention!.since,
  };
}

/** `session`'s `AskUserQuestion`, held by Nakama (Q84). */
function heldQuestion(session: SessionSummary): PendingPermission {
  return {
    id: 'attention-q',
    session: session.key,
    agent_id: null,
    tool_name: 'AskUserQuestion',
    asked: session.attentions[0]!.since,
    wait: session.attentions[0]!.since,
  };
}

/** The section inside a `<main>`, as the shell renders screens, so axe checks landmarks. */
const Page = defineComponent({ render: () => h('main', [h(NeedsSection)]) });

async function render(): Promise<VueWrapper> {
  wrapper = mount(Page, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

/** Visible text only: a relative time's spoken form is for screen readers. */
function visible(element: DOMWrapper<Element>): string {
  return element.find('[aria-hidden="true"]').text();
}

/** An element's text as shown on screen: without the parts only screen readers get. */
function shownText(element: DOMWrapper<Element>): string {
  const copy = element.element.cloneNode(true);
  if (!(copy instanceof Element)) throw new Error('not an element');
  for (const hidden of copy.querySelectorAll('.visually-hidden')) hidden.remove();
  return (copy.textContent ?? '').replaceAll(/\s+/g, ' ').trim();
}

interface CardText {
  kind: string;
  time: string;
  where: string;
  title: string;
  ask: string | null;
  code: string | null;
  question: string | null;
  actions: string[];
  open: string;
}

function cardTexts(view: VueWrapper): CardText[] {
  return view.findAll('[data-test="need"]').map((card) => {
    const optional = (test: string) => {
      const found = card.find(`[data-test="${test}"]`);
      return found.exists() ? found.text() : null;
    };
    return {
      kind: card.find('[data-test="attention-kind"]').text(),
      time: visible(card.find('[data-test="need-time"]')),
      where: shownText(card.find('[data-test="need-where"]')),
      title: card.find('[data-test="need-title"]').text(),
      ask: optional('need-ask'),
      code: optional('need-summary'),
      question: optional('need-question'),
      actions: card.findAll('[data-test="need-action"]').map((button) => button.text()),
      open: card.find('[data-test="need-open"]').attributes('href') ?? '',
    };
  });
}

const permission = (command: string, secondsAgo: number): Attention => ({
  request: { type: 'permission', tool_name: 'Bash', summary: command },
  since: agoUs(secondsAgo),
  agent_id: null,
  mcp_server: null,
});

/** The cards' titles, in order, each answered one marked. */
const titles = (view: VueWrapper) =>
  view.findAll('[data-test="need"]').map((card) => {
    const title = card.find('[data-test="need-title"]').text();
    return card.attributes('data-answered') === undefined ? title : `${title} (answered)`;
  });
const answer = async (id: string, title: string) => {
  await events.sessionsChanged.emit({
    sessions: [summary(id, { status: 'working', status_since: agoUs(0), title })],
  });
  await flushPromises();
};

/** A session whose main agent ends its turn asking `question`, its process running or not. */
function endOfTurn(origin: 'end_of_turn' | 'ask_user_question', running = true): SessionSummary {
  const asked: Attention = {
    request: {
      type: 'question',
      origin,
      question: 'Commit these changes?',
      options: [{ label: 'Commit' }, { label: 'Not yet' }],
      multi_select: false,
    },
    since: agoUs(30),
    agent_id: null,
    mcp_server: null,
  };
  return summary('wrap', {
    status: 'needs_you',
    attention: asked,
    attentions: [asked],
    process: { pid: 4242, liveness: running ? 'running' : 'unknown' },
  });
}

describe('NeedsSection (HOM-3)', () => {
  beforeEach(() => {
    listed = fixture();
    pending = [heldPermission()];
    decided = [];
    decideAnswer = () => null;
    answered = [];
    answerAnswer = () => null;
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    vi.useRealTimers();
  });

  it(
    'shows the fixture’s waits oldest first, with the fields of each kind (AC-2)',
    async () => {
      const question: Attention = {
        request: {
          type: 'question',
          origin: 'ask_user_question',
          question: 'Which name?',
          options: [{ label: 'stream', description: 'Matches the crate' }, { label: 'feed' }],
          multi_select: false,
        },
        since: agoUs(720),
        agent_id: null,
        mcp_server: null,
      };
      listed = fixture();
      pending = [heldPermission()];
      const asking = listed.find((session) => session.key.id === 'a-question')!;
      Object.assign(asking, {
        launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
        attention: question,
        attentions: [],
      });
      mockBackend();
      const view = await render();

      expect(view.find('h2').text()).toBe('Needs you');
      expect(cardTexts(view)).toEqual<CardText[]>([
        {
          kind: 'Question',
          time: '12m',
          where: 'alpha · Claude Desktop',
          title: 'Stream review',
          ask: null,
          code: null,
          question: 'Which name?',
          actions: ['stream', 'feed'],
          open: '#/agents/claude-code/a-question',
        },
        {
          kind: 'Permission',
          time: '4m',
          where: 'alpha',
          title: 'Hook helper',
          ask: 'Wants to run Bash',
          code: 'cargo add serde',
          question: null,
          actions: ['Allow once', 'Deny'],
          open: '#/agents/claude-code/a-perm',
        },
      ]);
      vi.useRealTimers();
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('answers a held permission with Allow once, and says the session asks too (RPL-2)', async () => {
    mockBackend();
    const view = await render();
    const perm = view.findAll('[data-test="need"]')[1]!;
    const note = perm.find('[data-test="need-note"]');
    // No remaining time (Q82): the session asks in its own window as well (FR-4).
    expect(note.text()).toBe('Also asking in the session');
    const buttons = perm.findAll('[data-test="need-action"]');
    expect(buttons.map((button) => button.text())).toEqual(['Allow once', 'Deny']);
    expect(perm.find('.btn-primary').text()).toBe('Allow once');
    for (const button of buttons) {
      expect(button.attributes('aria-disabled')).toBeUndefined();
      expect(button.attributes('aria-describedby')?.split(' ')).toContain(note.attributes('id'));
    }
    const allow = perm.find<HTMLElement>('[data-test="need-action"]').element;
    allow.focus();
    await buttons[0]!.trigger('click');
    await flushPromises();
    expect(decided).toEqual([
      { id: 'attention-perm', wait: heldPermission().wait, choice: 'allow' },
    ]);
    // What was chosen, beside the buttons, which stay but do nothing, so focus stays put.
    expect(perm.find('[data-test="need-decided"]').text()).toBe('Allowed');
    const after = perm.findAll('[data-test="need-action"]');
    expect(after.map((button) => button.attributes('aria-disabled'))).toEqual(['true', 'true']);
    expect(document.activeElement).toBe(allow);
    // The note is a live region from the start, and says the choice too.
    expect(perm.find('[data-test="need-note"]').attributes('role')).toBe('status');
    expect(perm.find('[data-test="need-note"]').text()).toBe('Allowed. Sent to the session.');
    await after[1]!.trigger('click');
    await flushPromises();
    expect(decided).toHaveLength(1);
  });

  it('denies, and says so when the session answered first', async () => {
    mockBackend();
    decideAnswer = () => {
      // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
      throw { kind: 'not_pending' };
    };
    const view = await render();
    const perm = view.findAll('[data-test="need"]')[1]!;
    await perm.findAll('[data-test="need-action"]')[1]!.trigger('click');
    await flushPromises();
    expect(decided).toEqual([
      { id: 'attention-perm', wait: heldPermission().wait, choice: 'deny' },
    ]);
    expect(perm.find('[data-test="need-note"]').text()).toBe('Already answered in the session.');
    const buttons = perm.findAll('[data-test="need-action"]');
    expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual(['true', 'true']);
  });

  it('keeps the buttons to try again when sending failed', async () => {
    mockBackend();
    decideAnswer = () => {
      throw new Error('no backend');
    };
    const view = await render();
    const perm = view.findAll('[data-test="need"]')[1]!;
    await perm.findAll('[data-test="need-action"]')[0]!.trigger('click');
    await flushPromises();
    expect(perm.find('[data-test="need-note"]').text()).toBe(
      'Could not send your answer. Try again, or answer in the session.',
    );
    decideAnswer = () => null;
    await perm.findAll('[data-test="need-action"]')[0]!.trigger('click');
    await flushPromises();
    expect(decided).toHaveLength(2);
    expect(perm.find('[data-test="need-decided"]').text()).toBe('Allowed');
  });

  it('follows the held requests live: a request no longer held is answered in the session', async () => {
    mockBackend();
    const view = await render();
    const perm = () => view.findAll('[data-test="need"]')[1]!;
    await events.pendingPermissionsChanged.emit({ pending: [], decided: [] });
    await flushPromises();
    expect(perm().findAll('[data-test="need-action"]')).toHaveLength(0);
    expect(perm().find('[data-test="need-note"]').text()).toBe(
      'Answer in the session. Nakama is not holding this request.',
    );
    await events.pendingPermissionsChanged.emit({ pending: [heldPermission()], decided: [] });
    await flushPromises();
    expect(perm().findAll('[data-test="need-action"]')).toHaveLength(2);
  });

  it('shows a choice made in another window (the popover)', async () => {
    mockBackend();
    const view = await render();
    const perm = () => view.findAll('[data-test="need"]')[1]!;
    await events.pendingPermissionsChanged.emit({
      pending: [],
      decided: [{ request: heldPermission(), choice: 'deny' }],
    });
    await flushPromises();
    expect(perm().find('[data-test="need-decided"]').text()).toBe('Denied');
    expect(perm().find('[data-test="need-note"]').text()).toBe('Denied. Sent to the session.');
    expect(decided).toEqual([]);
  });

  it('says to answer a question without options in the session', async () => {
    mockBackend();
    const view = await render();
    const question = view.findAll('[data-test="need"]')[0]!;
    expect(question.find('[data-test="need-note"]').text()).toBe('Answer in the session');
    // The question in the fixture offers no options: only the note and the link.
    expect(question.findAll('button')).toHaveLength(0);
  });

  it('names the session in each link for screen readers', async () => {
    mockBackend();
    const view = await render();
    expect(view.findAll('[data-test="need-open"]').map((link) => link.text())).toEqual([
      'Open conversation: Stream review',
      'Open conversation: Hook helper',
    ]);
  });

  it('adds a card as a session starts waiting and removes it once answered (AC-3)', async () => {
    mockBackend();
    const view = await render();
    const ids = () => cardTexts(view).map((card) => card.title);
    expect(ids()).toEqual(['Stream review', 'Hook helper']);

    // A working session asks for permission: newest, so last.
    const asked = permission('rm -r dist', 0);
    await events.sessionsChanged.emit({
      sessions: [
        summary('b-work', {
          ...folder(`${HOME}/work/beta`),
          status: 'needs_you',
          status_since: agoUs(0),
          title: 'Socket server',
          attention: asked,
          attentions: [asked],
        }),
      ],
    });
    await flushPromises();
    expect(ids()).toEqual(['Stream review', 'Hook helper', 'Socket server']);
    expect(cardTexts(view)[2]).toMatchObject({
      where: 'beta',
      code: 'rm -r dist',
      time: 'just now',
    });

    // Its time ticks.
    vi.advanceTimersByTime(60_000);
    await flushPromises();
    expect(cardTexts(view)[2]?.time).toBe('1m');

    // The question is answered: its card leaves.
    await events.sessionsChanged.emit({
      sessions: [
        summary('a-question', {
          status: 'working',
          status_since: agoUs(0),
          title: 'Stream review',
        }),
      ],
    });
    await flushPromises();
    expect(ids()).toEqual(['Hook helper', 'Socket server']);
  });

  it('shows a sub-agent’s wait as a card of its own, tagged', async () => {
    const main = permission('ls', 120);
    const sub: Attention = { ...permission('pwd', 60), agent_id: 'agent-1' };
    listed = [
      summary('both', {
        status: 'needs_you',
        status_since: agoUs(120),
        attention: main,
        attentions: [main, sub],
      }),
    ];
    mockBackend();
    const view = await render();
    const cards = view.findAll('[data-test="need"]');
    expect(cards.map((card) => card.find('[data-test="need-summary"]').text())).toEqual([
      'ls',
      'pwd',
    ]);
    expect(cards.map((card) => card.find('[data-test="need-sub-agent"]').exists())).toEqual([
      false,
      true,
    ]);
  });

  it('sends an end-of-turn question’s option to its live session as a message (RPL-5)', async () => {
    listed = [endOfTurn('end_of_turn')];
    mockBackend();
    const view = await render();
    const card = view.get('[data-test="need"]');
    expect(card.get('[data-test="need-note"]').text()).toBe(
      'Sends your choice to the session as a message.',
    );
    const buttons = card.findAll('[data-test="need-action"]');
    expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual([
      undefined,
      undefined,
    ]);
    await buttons[0]!.trigger('click');
    // A second pick while the first is on its way sends nothing.
    await buttons[1]!.trigger('click');
    await flushPromises();
    expect(answered).toEqual([
      {
        key: { source: 'claude-code', id: 'wrap' },
        since: listed[0]!.attentions[0]!.since,
        option: 'Commit',
      },
    ]);
    expect(card.get('[data-test="need-decided"]').text()).toBe('Sent “Commit”');
    expect(card.get('[data-test="need-note"]').text()).toBe('Sent “Commit”. Sent to the session.');
    // The options stay, inert, so focus is not lost.
    expect(
      card.findAll('[data-test="need-action"]').map((button) => button.attributes('aria-disabled')),
    ).toEqual(['true', 'true']);
  });

  it('shows an answer sent from another window, and sends none of its own (RPL-5)', async () => {
    listed = [endOfTurn('end_of_turn')];
    mockBackend();
    const view = await render();
    const card = view.get('[data-test="need"]');
    const wait = listed[0]!.attentions[0]!;
    await events.questionsAnswered.emit({
      answered: [{ session: listed[0]!.key, since: wait.since, option: 'Not yet' }],
    });
    await flushPromises();
    expect(card.get('[data-test="need-decided"]').text()).toBe('Sent “Not yet”');
    await card.findAll('[data-test="need-action"]')[0]!.trigger('click');
    await flushPromises();
    expect(answered).toEqual([]);
  });

  it('never offers to answer a session that skips permission prompts (Q85)', async () => {
    listed = [{ ...endOfTurn('end_of_turn'), permission_mode: 'bypassPermissions' }];
    mockBackend();
    const view = await render();
    const card = view.get('[data-test="need"]');
    expect(card.get('[data-test="need-note"]').text()).toBe('Answer in the session');
    expect(
      card.findAll('[data-test="need-action"]').map((button) => button.attributes('aria-disabled')),
    ).toEqual(['true', 'true']);
  });

  it('says why an option was not sent, and keeps it to try again only after a failure', async () => {
    listed = [endOfTurn('end_of_turn')];
    mockBackend();
    answerAnswer = () => {
      throw new Error('timed out');
    };
    const view = await render();
    const card = view.get('[data-test="need"]');
    await card.findAll('[data-test="need-action"]')[0]!.trigger('click');
    await flushPromises();
    expect(card.get('[data-test="need-note"]').text()).toBe(
      'Could not send your answer. Try again, or answer in the session.',
    );
    answerAnswer = () => {
      // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
      throw { kind: 'no_socket' };
    };
    await card.findAll('[data-test="need-action"]')[1]!.trigger('click');
    await flushPromises();
    expect(answered).toHaveLength(2);
    expect(card.get('[data-test="need-note"]').text()).toBe(
      'Nakama cannot message this session. Answer in the session.',
    );
    expect(
      card.findAll('[data-test="need-action"]').map((button) => button.attributes('aria-disabled')),
    ).toEqual(['true', 'true']);
  });

  it('answers Claude Code’s own question through the call Nakama holds (Q84)', async () => {
    const session = endOfTurn('ask_user_question', false);
    listed = [session];
    pending = [
      {
        id: 'attention-q',
        session: session.key,
        agent_id: null,
        tool_name: 'AskUserQuestion',
        asked: session.attentions[0]!.since,
        wait: session.attentions[0]!.since,
      },
    ];
    mockBackend();
    const view = await render();
    const card = view.get('[data-test="need"]');
    expect(card.get('[data-test="need-note"]').text()).toBe('Also asking in the session');
    const buttons = card.findAll('[data-test="need-action"]');
    expect(buttons.map((button) => button.text())).toEqual(['Commit', 'Not yet']);
    expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual([
      undefined,
      undefined,
    ]);
    await buttons[1]!.trigger('click');
    await flushPromises();
    expect(answered).toEqual([
      { held: { id: 'attention-q', wait: session.attentions[0]!.since, option: 'Not yet' } },
    ]);
    expect(card.get('[data-test="need-decided"]').text()).toBe('Sent “Not yet”');
  });

  it(
    'answers Claude Code’s own question Nakama holds in the user’s own words, “Other” (Q84)',
    async () => {
      const session = endOfTurn('ask_user_question', false);
      listed = [session];
      pending = [heldQuestion(session)];
      mockBackend();
      const view = await render();
      const card = view.get('[data-test="need"]');
      expect(card.find('[data-test="need-words"]').exists()).toBe(false);
      const other = card.get('[data-test="need-other"]');
      expect(other.text()).toBe('Other');
      expect(other.attributes('aria-expanded')).toBe('false');
      await other.trigger('click');
      await flushPromises();
      expect(other.attributes('aria-expanded')).toBe('true');
      const form = card.get('[data-test="need-words"]');
      expect(other.attributes('aria-controls')).toBe(form.attributes('id'));
      const field = card.get<HTMLTextAreaElement>('[data-test="need-words-field"]');
      expect(document.activeElement).toBe(field.element);
      expect(field.attributes('aria-label')).toBe('Your answer');
      const send = card.get('[data-test="need-words-send"]');

      // Blank words send nothing, and Send says what it needs.
      expect(send.attributes('aria-disabled')).toBe('true');
      const described = send.attributes('aria-describedby')!.split(' ');
      expect(described).toHaveLength(2);
      expect(document.getElementById(described[0]!)?.textContent).toBe(
        'Type an answer to send it.',
      );
      await field.setValue('  \n ');
      await form.trigger('submit');
      await flushPromises();
      expect(answered).toEqual([]);

      // Longer than the backend's cap: said, and sent nothing.
      await field.setValue('x'.repeat(20_001));
      expect(card.get('[data-test="need-words-limit"]').text()).toBe('At most 20,000 characters.');
      expect(field.attributes('aria-invalid')).toBe('true');
      expect(send.attributes('aria-disabled')).toBe('true');
      await form.trigger('submit');
      await flushPromises();
      expect(answered).toEqual([]);

      // The user's words, as typed; Enter sends.
      await field.setValue(' Amend the last commit ');
      expect(card.find('[data-test="need-words-limit"]').exists()).toBe(false);
      expect(send.attributes('aria-disabled')).toBeUndefined();
      expect(send.attributes('aria-describedby')!.split(' ')).toEqual([described[1]]);
      await field.trigger('keydown', { key: 'Enter' });
      await flushPromises();
      expect(answered).toEqual([
        {
          words: {
            id: 'attention-q',
            wait: session.attentions[0]!.since,
            text: ' Amend the last commit ',
          },
        },
      ]);
      expect(card.get('[data-test="need-decided"]').text()).toBe('Sent “ Amend the last commit ”');

      // Once sent, everything stays, inert, and nothing more is sent.
      expect(other.attributes('aria-disabled')).toBe('true');
      expect(send.attributes('aria-disabled')).toBe('true');
      expect(field.attributes('readonly')).toBeDefined();
      await form.trigger('submit');
      await card.findAll('[data-test="need-action"]')[0]!.trigger('click');
      await flushPromises();
      expect(answered).toHaveLength(1);
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('offers “Other” only on Claude Code’s own question Nakama holds', async () => {
    for (const session of [endOfTurn('end_of_turn'), endOfTurn('ask_user_question', false)]) {
      listed = [session];
      pending = [];
      mockBackend();
      // oxlint-disable-next-line no-await-in-loop -- one render per case
      const view = await render();
      expect(view.find('[data-test="need-other"]').exists()).toBe(false);
      view.unmount();
      wrapper = null;
    }
  });

  it('sends nothing once the session answered the question itself (probe Q-8)', async () => {
    const session = endOfTurn('ask_user_question', false);
    listed = [session];
    pending = [heldQuestion(session)];
    mockBackend();
    const view = await render();
    const card = view.get('[data-test="need"]');
    await card.get('[data-test="need-other"]').trigger('click');
    await flushPromises();
    const field = card.get<HTMLTextAreaElement>('[data-test="need-words-field"]');
    await field.setValue('Teal');
    // Answered in the terminal: the app ended the hold.
    await events.pendingPermissionsChanged.emit({ pending: [], decided: [] });
    await flushPromises();
    expect(card.get('[data-test="need-words-send"]').attributes('aria-disabled')).toBe('true');
    await field.trigger('keydown', { key: 'Enter' });
    await card.get('[data-test="need-words"]').trigger('submit');
    await card.findAll('[data-test="need-action"]')[0]!.trigger('click');
    await flushPromises();
    expect(answered).toEqual([]);
  });

  it('forgets the words of “Other” when the same agent asks again (review)', async () => {
    const session = endOfTurn('ask_user_question', false);
    listed = [session];
    pending = [heldQuestion(session)];
    mockBackend();
    const view = await render();
    const card = () => view.get('[data-test="need"]');
    await card().get('[data-test="need-other"]').trigger('click');
    await flushPromises();
    const field = card().get<HTMLTextAreaElement>('[data-test="need-words-field"]');
    await field.setValue('Amend it');
    await field.trigger('keydown', { key: 'Enter' });
    await flushPromises();
    expect(answered).toHaveLength(1);
    expect(document.activeElement).toBe(field.element);

    // The same agent asks its next question: the same card, a new wait, held again.
    const asked: Attention = { ...session.attentions[0]!, since: agoUs(5) };
    const next = { ...session, attention: asked, attentions: [asked] };
    await events.pendingPermissionsChanged.emit({
      pending: [{ ...heldQuestion(next), id: 'attention-q2' }],
      decided: [],
    });
    await events.sessionsChanged.emit({ sessions: [next] });
    await flushPromises();
    expect(view.findAll('[data-test="need"]')).toHaveLength(1);
    expect(card().find('[data-test="need-words"]').exists()).toBe(false);
    const other = card().get('[data-test="need-other"]');
    expect(other.attributes('aria-expanded')).toBe('false');
    expect(other.attributes('aria-disabled')).toBeUndefined();
    expect(document.activeElement).toBe(other.element);

    // Opened again, the field is empty: one more Enter sends nothing.
    await other.trigger('click');
    await flushPromises();
    const again = card().get<HTMLTextAreaElement>('[data-test="need-words-field"]');
    expect(again.element.value).toBe('');
    await again.trigger('keydown', { key: 'Enter' });
    await flushPromises();
    expect(answered).toHaveLength(1);
  });

  it('shows Claude Code’s own question Nakama does not hold, or a session not known to run, to answer in the session (FR-15)', async () => {
    for (const session of [endOfTurn('ask_user_question'), endOfTurn('end_of_turn', false)]) {
      listed = [session];
      mockBackend();
      // oxlint-disable-next-line no-await-in-loop -- one render per case
      const view = await render();
      const card = view.get('[data-test="need"]');
      expect(card.get('[data-test="need-note"]').text()).toBe('Answer in the session');
      const buttons = card.findAll('[data-test="need-action"]');
      expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual(['true', 'true']);
      // oxlint-disable-next-line no-await-in-loop -- one click per case
      await buttons[0]!.trigger('click');
      expect(answered).toEqual([]);
      expect(card.find('[data-test="need-open"]').exists()).toBe(true);
      wrapper?.unmount();
      wrapper = null;
    }
  });

  it('names an MCP server’s form and a question that takes several options', async () => {
    const form: Attention = {
      request: {
        type: 'question',
        origin: 'mcp_elicitation',
        question: 'Pick the boards',
        options: [{ label: 'Bugs' }, { label: 'Ideas' }],
        multi_select: true,
      },
      since: agoUs(30),
      agent_id: null,
      mcp_server: 'tracker',
    };
    listed = [summary('form', { status: 'needs_you', attention: form, attentions: [form] })];
    mockBackend();
    const view = await render();
    expect(view.find('[data-test="need-form"]').text()).toBe('Form from tracker');
    expect(view.find('[data-test="need"]').text()).toContain('Pick one or more');
    expect(view.findAll('[data-test="need-action"]').map((button) => button.text())).toEqual([
      'Bugs',
      'Ideas',
    ]);
  });

  it('shows the agent’s message for a permission without a summary', async () => {
    const asked: Attention = {
      request: { type: 'permission', tool_name: null, message: 'Claude needs your permission' },
      since: agoUs(5),
      agent_id: null,
      mcp_server: null,
    };
    listed = [summary('m', { status: 'needs_you', attention: asked, attentions: [asked] })];
    mockBackend();
    const view = await render();
    expect(view.find('[data-test="need-ask"]').text()).toBe('Wants permission');
    expect(view.find('[data-test="need-message"]').text()).toBe('Claude needs your permission');
    expect(view.find('[data-test="need-summary"]').exists()).toBe(false);
  });

  it(
    'says nothing needs you when no session waits (FR-7)',
    async () => {
      listed = fixture().filter((session) => session.status !== 'needs_you');
      mockBackend();
      const view = await render();
      expect(view.find('[data-test="need"]').exists()).toBe(false);
      expect(view.find('[data-test="needs-empty"] .empty-state-title').text()).toBe(
        'Nothing needs you',
      );
      vi.useRealTimers();
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('renders agent text as text, never as HTML', async () => {
    const asked = permission('<img src=x onerror=alert(1)>', 5);
    listed = [
      summary('x', {
        status: 'needs_you',
        title: '<b>bold</b>',
        attention: asked,
        attentions: [asked],
      }),
    ];
    mockBackend();
    const view = await render();
    expect(view.find('[data-test="need"] img').exists()).toBe(false);
    expect(view.find('[data-test="need"] b').exists()).toBe(false);
    expect(view.find('[data-test="need-summary"]').text()).toBe('<img src=x onerror=alert(1)>');
  });

  describe('while the pointer or focus is in the section (FR-8)', () => {
    const asked = permission('make', 0);
    const newWait = summary('fresh', {
      status: 'needs_you',
      status_since: agoUs(0),
      title: 'Fresh wait',
      attention: asked,
      attentions: [asked],
    });

    it('keeps an answered card in place and adds new ones at the end, then puts them in order', async () => {
      mockBackend();
      const view = await render();
      const section = view.find('[data-test="needs"]');
      await section.trigger('pointerenter');

      await answer('a-question', 'Stream review');
      expect(titles(view)).toEqual(['Stream review (answered)', 'Hook helper']);
      expect(view.find('[data-answered] [data-test="need-note"]').text()).toBe(
        'Answered. This card leaves once the pointer or focus leaves Needs you.',
      );
      // Its wait is over: no running time, and it stays so as the clock ticks.
      const held = view.find('[data-answered]');
      expect(held.find('[data-test="need-time"]').exists()).toBe(false);
      expect(held.find('[data-test="need-answered"]').text()).toBe('Answered');
      vi.advanceTimersByTime(30_000);
      await flushPromises();
      expect(view.find('[data-answered] [data-test="need-answered"]').text()).toBe('Answered');
      expect(view.find('[data-answered] [data-test="need-time"]').exists()).toBe(false);
      // A card still waiting keeps its time.
      expect(
        view.find('[data-test="need"]:not([data-answered]) [data-test="need-time"]').exists(),
      ).toBe(true);
      await events.sessionsChanged.emit({ sessions: [newWait] });
      await flushPromises();
      expect(titles(view)).toEqual(['Stream review (answered)', 'Hook helper', 'Fresh wait']);

      await section.trigger('pointerleave');
      await flushPromises();
      expect(titles(view)).toEqual(['Hook helper', 'Fresh wait']);
    });

    it(`lets go of a pointer that has not moved for ${HOLD_MAX_MS / 1000} seconds`, async () => {
      mockBackend();
      const view = await render();
      await view.find('[data-test="needs"]').trigger('pointerenter');
      await answer('a-question', 'Stream review');
      expect(titles(view)).toEqual(['Stream review (answered)', 'Hook helper']);
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(titles(view)).toEqual(['Hook helper']);
    });

    it('keeps focus in a card whose held request goes before the session moves on', async () => {
      // Answered in the terminal: the held requests change first, and Allow and Deny go.
      mockBackend();
      const view = await render();
      const card = () => view.findAll('[data-test="need"]')[1]!;
      const allow = card().get<HTMLElement>('[data-test="need-action"]').element;
      allow.focus();
      await events.pendingPermissionsChanged.emit({ pending: [], decided: [] });
      await flushPromises();
      expect(card().find('[data-test="need-action"]').exists()).toBe(false);
      expect(allow.isConnected).toBe(false);
      expect(document.activeElement).not.toBe(document.body);
      expect(card().element.contains(document.activeElement)).toBe(true);
    });

    it('keeps focus in a card whose wait changes kind under it', async () => {
      // The main agent's question is answered in the session, and it asks for a permission: the
      // same card (its session and agent), whose options are gone.
      const session = endOfTurn('end_of_turn');
      listed = [session];
      pending = [];
      mockBackend();
      const view = await render();
      const option = view.find<HTMLElement>('[data-test="need-action"]').element;
      option.focus();
      await view.find('[data-test="needs"]').trigger('focusin');
      const permissionWait: Attention = {
        request: { type: 'permission', tool_name: 'Bash', summary: 'cargo add serde' },
        since: agoUs(5),
        agent_id: null,
        mcp_server: null,
      };
      await events.sessionsChanged.emit({
        sessions: [{ ...session, attention: permissionWait, attentions: [permissionWait] }],
      });
      await flushPromises();
      const card = view.get('[data-test="need"]');
      expect(card.attributes('data-kind')).toBe('permission');
      expect(option.isConnected).toBe(false);
      expect(document.activeElement).not.toBe(document.body);
      expect(card.element.contains(document.activeElement)).toBe(true);
    });

    it('moves focus to the next card when the focused card leaves, then to the heading', async () => {
      mockBackend();
      const view = await render();
      const section = view.find('[data-test="needs"]');
      const link = view.find<HTMLElement>('[data-test="need-open"]').element;
      link.focus();
      await section.trigger('focusin');

      // Answered: held in place while focus is in it.
      await answer('a-question', 'Stream review');
      expect(titles(view)).toEqual(['Stream review (answered)', 'Hook helper']);
      expect(document.activeElement).toBe(link);

      // The hold lets go: the card leaves and focus goes to the card now in its place.
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(titles(view)).toEqual(['Hook helper']);
      const allow = view.find<HTMLElement>('[data-test="need-action"]').element;
      expect(document.activeElement).toBe(allow);

      // The last card leaves: focus goes to the section's heading.
      await section.trigger('focusin');
      await answer('a-perm', 'Hook helper');
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(view.find('[data-test="need"]').exists()).toBe(false);
      expect(document.activeElement).toBe(view.find('#needs-heading').element);
    });
  });
});
