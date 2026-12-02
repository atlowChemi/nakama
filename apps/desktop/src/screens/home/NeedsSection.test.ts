import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { type DOMWrapper, flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';

import { type Attention, events, type SessionSummary } from '../../bindings';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import NeedsSection from './NeedsSection.vue';
import { HOLD_MAX_MS } from './useExpiryHold';

let listed: SessionSummary[] = [];
let wrapper: VueWrapper | null = null;

function mockBackend(): void {
  mockIPC(
    (cmd) => {
      if (cmd === 'list_sessions') return listed;
      if (cmd === 'plugin:path|resolve_directory') return HOME;
      return undefined;
    },
    { shouldMockEvents: true },
  );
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

describe('NeedsSection (HOM-3)', () => {
  beforeEach(() => {
    listed = fixture();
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

  it('shows every button but keeps it from acting, and says why and where to answer', async () => {
    mockBackend();
    const view = await render();
    const [question, perm] = view.findAll('[data-test="need"]');
    for (const card of [question!, perm!]) {
      const note = card.find('[data-test="need-note"]');
      expect(note.text()).toBe(
        'Answer in the app the session runs in for now. Answering from Nakama comes in a later version.',
      );
      const id = note.attributes('id');
      expect(id).toBeTruthy();
      for (const button of card.findAll('button')) {
        expect(button.attributes('aria-disabled')).toBe('true');
        expect(button.attributes('disabled')).toBeUndefined();
        expect(button.attributes('aria-describedby')?.split(' ')).toContain(id);
      }
    }
    // The question in the fixture offers no options: only the note and the link.
    expect(question!.findAll('button')).toHaveLength(0);
    expect(perm!.find('.btn-primary').text()).toBe('Allow once');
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
