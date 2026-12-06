import { HOLD_MAX_MS } from '@nakama/ui/focus/useHold';
import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { h } from 'vue';
import { createMemoryHistory, type Router, RouterView } from 'vue-router';

import {
  type Attention,
  type ConversationChange,
  events,
  type PendingPermission,
  type RevealError,
  type SessionSummary,
} from '../../bindings';
import { createAppRouter, sessionPath } from '../../shell/router';
import { STORAGE_KEYS } from '../../shell/storage';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import { CLEAN_STATS } from './conversationFixtures';
import { agentsFixture, DESKTOP_PID } from './fixtures';
import { ENDED_PAGE } from './list';
import { RAIL_INLINE_MIN_WIDTH } from './useAgentsLayout';

let wrapper: VueWrapper | null = null;

/** Each `mark_session_read` the screen sent: the session's id and `through`. */
let marked: { id: string; through: number | null }[] = [];
/** `mark_session_read` rejects with this while set. */
let markError: { kind: 'storage'; message: string } | null = null;
/** The sessions `reveal_transcript` was asked for, by id. */
let revealed: string[] = [];
/** `reveal_transcript` rejects with this while set. */
let revealError: RevealError | null = null;
/** `reveal_transcript` answers once this settles, while set. */
let revealGate: Promise<void> | null = null;
/** The permission requests Nakama holds (RPL-2b), and each `decide_permission` call. */
let held: PendingPermission[] = [];
let decided: unknown[] = [];
/** The conversation number the last `open_conversation` named. */
let openedConversation: number | null = null;

/** `reveal_transcript`'s answer: after {@link revealGate}, {@link revealError} or nothing. */
async function answerReveal(): Promise<null> {
  await revealGate;
  // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
  if (revealError) throw revealError;
  return null;
}

/**
 * Mocks the backend: `list_sessions` answers `sessions`, or rejects with `error`.
 * `mark_session_read` is recorded in {@link marked} and, as the backend does, clears Unread through
 * the session's newest message and says so in `sessions_changed`.
 */
function mockBackend(sessions: SessionSummary[], error?: { kind: 'storage'; message: string }) {
  mockIPC(
    (cmd, args) => {
      if (cmd === 'list_sessions') {
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        if (error) throw error;
        return sessions;
      }
      if (cmd === 'open_conversation') {
        openedConversation = conversationArg(args);
        return null;
      }
      if (cmd === 'reveal_transcript') {
        revealed.push(keyId(args));
        return answerReveal();
      }
      if (cmd === 'list_pending_permissions') return { pending: held, decided: [] };
      if (cmd === 'decide_permission') {
        decided.push(args);
        return null;
      }
      if (cmd === 'mark_session_read') {
        const { id, through } = markArgs(args);
        marked.push({ id, through });
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        if (markError) throw markError;
        const index = sessions.findIndex((session) => session.key.id === id);
        const session = sessions[index];
        if (session?.unread && through !== null && (session.last_message_at ?? 0) <= through) {
          sessions[index] = { ...session, unread: false };
          void events.sessionsChanged.emit({ sessions: [sessions[index]] });
        }
        return null;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
}

/** The arguments of `mark_session_read`. */
/** The id of the session key a command was called with. */
function keyId(args: unknown): string {
  if (typeof args === 'object' && args !== null && 'key' in args) {
    const { key } = args;
    if (typeof key === 'object' && key !== null && 'id' in key && typeof key.id === 'string') {
      return key.id;
    }
  }
  throw new Error('the command needs a session key');
}

/** The conversation `open_conversation` was asked for, or `null` without one. */
function conversationArg(args: unknown): number | null {
  if (typeof args === 'object' && args !== null && 'conversation' in args) {
    const { conversation } = args;
    if (typeof conversation === 'number') return conversation;
  }
  return null;
}

function markArgs(args: unknown): { id: string; through: number | null } {
  if (typeof args === 'object' && args !== null && 'through' in args) {
    const { through } = args;
    if (through === null || typeof through === 'number') return { id: keyId(args), through };
  }
  throw new Error('mark_session_read needs a key and through');
}

/** The unread session's newest message, as the fixture has it. */
const unreadMessageAt = () =>
  agentsFixture().find((session) => session.key.id === 'o-unread')!.last_message_at;

/** Sets what the page says about being shown, as macOS does when the window hides or shows. */
function setVisible(visible: boolean): void {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    get: () => (visible ? 'visible' : 'hidden'),
  });
  document.dispatchEvent(new Event('visibilitychange'));
}

/** Mounts the app's routes on `path`, in memory, with only the routed screen rendered. */
async function render(
  path: string,
  sessions: SessionSummary[] = agentsFixture(),
): Promise<{ view: VueWrapper; router: Router }> {
  mockBackend(sessions);
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  wrapper = mount(
    { render: () => h(RouterView) },
    {
      attachTo: document.body,
      global: { plugins: [router] },
    },
  );
  await router.isReady();
  await flushPromises();
  return { view: wrapper, router };
}

const rail = (view: VueWrapper) => view.find('[data-test="details-rail"]');
const pending = (view: VueWrapper) => view.findAll('[data-test="pending-ask"]');
const fixtureOf = (id: string) => agentsFixture().find((session) => session.key.id === id)!;
const railValue = (view: VueWrapper, id: string) => rail(view).find(`dd[data-id="${id}"]`).text();
const rows = (view: VueWrapper) => view.findAll<HTMLElement>('[data-test="agent-row"]');
const titles = (view: VueWrapper) =>
  rows(view).map((row) => row.find('[data-test="agent-row-title"]').text());
const chip = (view: VueWrapper, id: string) =>
  view.find(`[data-test="filter-chip"][data-chip="${id}"]`);
const chipCount = (view: VueWrapper, id: string) =>
  Number(chip(view, id).find('[data-test="filter-chip-count"]').text());
const selectedRows = (view: VueWrapper) =>
  rows(view).filter((row) => row.attributes('aria-current') === 'page');
const pressedChip = (view: VueWrapper) =>
  view.find('[data-test="filter-chip"][aria-pressed="true"]').attributes('data-chip');
const rowNamed = (view: VueWrapper, title: string) => {
  const found = rows(view).find(
    (row) => row.find('[data-test="agent-row-title"]').text() === title,
  );
  if (!found) throw new Error(`no row ${title}`);
  return found;
};

const listToggle = (view: VueWrapper) => view.find<HTMLElement>('[data-test="list-toggle"]');
const railToggle = (view: VueWrapper) => view.find<HTMLElement>('[data-test="rail-toggle"]');
const side = (view: VueWrapper) => view.find<HTMLElement>('[data-test="agents-side"]');
const listShown = (view: VueWrapper) => side(view).element.style.display !== 'none';
const railPlace = (view: VueWrapper) => view.find<HTMLElement>('.agents').element.dataset['rail'];

/** A toggle's accessible name: its tooltip, which labels it. */
function nameOf(toggle: { attributes(name: string): string | undefined }): string {
  const ids = toggle.attributes('aria-labelledby')?.split(' ') ?? [];
  return ids.map((id) => document.getElementById(id)?.textContent.trim() ?? '').join(' ');
}

/** Presses Escape on `target` (the body by default); returns whether something took it. */
function escape(target: EventTarget = document.body): boolean {
  const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  target.dispatchEvent(event);
  return event.defaultPrevented;
}

function shortcut(): void {
  window.dispatchEvent(
    new KeyboardEvent('keydown', { key: 's', code: 'KeyS', ctrlKey: true, metaKey: true }),
  );
}

/**
 * The screen's main area (its frame) measures `width` points wide. Every other element measures 0,
 * as it does in the test DOM, which has no layout.
 */
function mainArea(width: number): void {
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(function measured(
    this: HTMLElement,
  ) {
    return this.classList.contains('agents-frame') ? width : 0;
  });
}

/** One working session, then `count` ended ones, newest first. */
function withEnded(count: number): SessionSummary[] {
  return [
    summary('live', { status: 'working', title: 'Live one' }),
    ...Array.from({ length: count }, (_, index) =>
      summary(`e${index}`, {
        status: 'ended',
        status_since: agoUs(index + 1),
        title: `Ended ${index}`,
      }),
    ),
  ];
}

/** Socket server (b-work) finishes its turn: it leaves Working. */
const socketIdle = () =>
  summary('b-work', {
    ...agentsFixture().find((session) => session.key.id === 'b-work')!,
    status: 'idle',
    status_since: agoUs(0),
  });

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  marked = [];
  markError = null;
  revealed = [];
  revealError = null;
  revealGate = null;
  held = [];
  decided = [];
  openedConversation = null;
  // Back to jsdom's own answer.
  Reflect.deleteProperty(document, 'visibilityState');
  localStorage.removeItem(STORAGE_KEYS.agentsListHidden);
  localStorage.removeItem(STORAGE_KEYS.agentsRailOpen);
  vi.restoreAllMocks();
  resetTooltips();
  clearMocks();
});

/** The request Nakama holds for `wait` of the fixture's `a-perm` session (RPL-2b). */
function holding(wait: Attention): PendingPermission {
  return {
    id: `request-${wait.agent_id ?? 'main'}`,
    session: fixtureOf('a-perm').key,
    agent_id: wait.agent_id,
    tool_name: 'Bash',
    asked: wait.since,
    wait: wait.since,
  };
}

describe('the Agents screen', () => {
  it('shows as many rows as each chip counts (PRD 08 AC-5)', async () => {
    const { view } = await render('/agents');

    expect(view.find('h1').text()).toBe('Agents');
    expect(view.find('[data-test="agents-live"]').text()).toBe('9 live');
    expect(view.findAll('[data-test="filter-chip"]').map((element) => element.text())).toEqual([
      'All 10',
      'Needs you 2',
      'Working 3',
      'Unread 1',
      'Idle 3',
      'Ended 1',
    ]);

    for (const id of ['needs_you', 'working', 'unread', 'idle', 'ended', 'all']) {
      // oxlint-disable-next-line no-await-in-loop -- one chip at a time
      await chip(view, id).trigger('click');
      expect(chip(view, id).attributes('aria-pressed')).toBe('true');
      expect(view.findAll('[aria-pressed="true"]')).toHaveLength(1);
      expect(rows(view)).toHaveLength(chipCount(view, id));
    }
  });

  it('lists rows in Home’s order, each with its status, project, tool, launcher and preview', async () => {
    const { view } = await render('/agents');

    expect(titles(view)).toEqual([
      'Stream review',
      'Hook helper',
      'Restore fixes',
      'Socket server',
      'Schema tests',
      'Tidy the stories',
      'Scratch',
      'Vault backup PR',
      'Portfolio',
      'Fix the flaky test',
    ]);
    const perm = rows(view)[1]!;
    expect(perm.attributes('data-status')).toBe('needs_you');
    expect(perm.find('[data-test="agent-row-status"]').text()).toBe('Needs you');
    expect(perm.find('[data-test="agent-row-project"]').text()).toContain('alpha');
    expect(perm.find('[data-test="agent-row-launcher"]').text()).toContain('Claude Desktop');
    expect(perm.find('[data-test="agent-row-preview"]').text()).toBe(
      'Wants to run Bash · cargo add serde',
    );
    expect(perm.find('[data-test="tool-tag"]').exists()).toBe(false);

    const unread = rows(view)[5]!;
    expect(unread.attributes('data-status')).toBe('unread');
    expect(unread.find('[data-test="tool-tag-text"]').text()).toBe('OpenCode');
    expect(unread.attributes('href')).toBe(sessionPath('opencode', 'o-unread'));
  });

  it('highlights the session the route selects, and none on #/agents', async () => {
    const { view, router } = await render(sessionPath('claude-code', 'a-perm'));

    expect(
      selectedRows(view).map((row) => row.find('[data-test="agent-row-title"]').text()),
    ).toEqual(['Hook helper']);
    expect(selectedRows(view)[0]!.classes()).toContain('agent-row--selected');
    expect(view.find('[data-test="conversation-title"]').text()).toBe('Hook helper');

    await router.push(sessionPath('claude-code', 'g-idle'));
    await flushPromises();
    expect(selectedRows(view).map((row) => row.attributes('href'))).toEqual([
      sessionPath('claude-code', 'g-idle'),
    ]);

    await router.push('/agents');
    await flushPromises();
    expect(selectedRows(view)).toHaveLength(0);
    expect(view.find('[data-test="conversation-pane"]').text()).toContain('Pick a session');
  });

  it('selects a row by its route when clicked, keeping the chip in effect', async () => {
    const { view, router } = await render('/agents');
    await chip(view, 'working').trigger('click');
    const target = rows(view)[1]!;

    await target.trigger('click');
    await flushPromises();

    expect(router.currentRoute.value.fullPath).toBe(sessionPath('claude-code', 'b-work'));
    // The same screen stays: the chip in effect and its rows are as they were.
    expect(chip(view, 'working').attributes('aria-pressed')).toBe('true');
    expect(titles(view)).toEqual(['Restore fixes', 'Socket server', 'Schema tests']);
    expect(selectedRows(view).map((row) => row.element)).toEqual([target.element]);
  });

  it('selects a session by its source as well as its id', async () => {
    const sessions = [...agentsFixture(), summary('o-unread', { title: 'Same id, Claude Code' })];
    const { view } = await render(sessionPath('opencode', 'o-unread'), sessions);

    expect(
      selectedRows(view).map((row) => row.find('[data-test="agent-row-title"]').text()),
    ).toEqual(['Tidy the stories']);
    expect(view.find('[data-test="conversation-title"]').text()).toBe('Tidy the stories');
  });

  it('switches to All when the route selects a session the chip leaves out', async () => {
    const { view, router } = await render('/agents');
    await chip(view, 'working').trigger('click');

    // A notification for a session that needs you, while Working is in effect.
    await router.push(sessionPath('claude-code', 'a-perm'));
    await flushPromises();

    expect(pressedChip(view)).toBe('all');
    expect(selectedRows(view)).toHaveLength(1);
    expect(selectedRows(view)[0]!.find('[data-test="agent-row-title"]').text()).toBe('Hook helper');

    // A selected session in the chip keeps it; a later change of its status does not switch it.
    await chip(view, 'working').trigger('click');
    await router.push(sessionPath('claude-code', 'b-work'));
    await flushPromises();
    expect(pressedChip(view)).toBe('working');
    await events.sessionsChanged.emit({ sessions: [socketIdle()] });
    await flushPromises();
    expect(pressedChip(view)).toBe('working');
    expect(selectedRows(view)).toHaveLength(0);
  });

  it(`shows ${ENDED_PAGE} ended rows at a time, and the one a link selects`, async () => {
    const { view, router } = await render('/agents', withEnded(ENDED_PAGE + 10));

    expect(rows(view)).toHaveLength(1 + ENDED_PAGE);
    expect(chipCount(view, 'all')).toBe(1 + ENDED_PAGE + 10);
    const more = view.find('[data-test="agents-more"]');
    expect(more.text()).toBe('Show 10 more ended');
    await more.trigger('click');
    expect(rows(view)).toHaveLength(1 + ENDED_PAGE + 10);
    expect(view.find('[data-test="agents-more"]').exists()).toBe(false);

    // A new chip starts from one page again; a link to a row further down shows it.
    await chip(view, 'ended').trigger('click');
    expect(rows(view)).toHaveLength(ENDED_PAGE);
    await router.push(sessionPath('claude-code', `e${ENDED_PAGE + 5}`));
    await flushPromises();
    expect(rows(view)).toHaveLength(ENDED_PAGE + 6);
    expect(selectedRows(view)).toHaveLength(1);
    expect(view.find('[data-test="agents-more"]').text()).toBe('Show 4 more ended');
  });

  it('moves between rows with the arrow keys, with one tab stop, and opens one with Return', async () => {
    const { view, router } = await render('/agents');
    const all = rows(view);
    expect(all.filter((row) => row.attributes('tabindex') === '0')).toHaveLength(1);

    all[0]!.element.focus();
    await all[0]!.trigger('focusin');
    await all[0]!.trigger('keydown', { key: 'ArrowDown' });
    expect(document.activeElement).toBe(all[1]!.element);
    await all[1]!.trigger('keydown', { key: 'Enter' });
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe(sessionPath('claude-code', 'a-perm'));
  });

  it('says when the route names a session Nakama does not have', async () => {
    const { view } = await render(sessionPath('claude-code', 'gone'));

    expect(selectedRows(view)).toHaveLength(0);
    expect(view.find('[data-test="conversation-pane"]').text()).toContain(
      'Nakama has no such session',
    );
  });

  it('keeps counts and rows live as sessions change', async () => {
    const { view } = await render('/agents');
    await chip(view, 'needs_you').trigger('click');

    await events.sessionsChanged.emit({
      sessions: [
        summary('a-idle', {
          status: 'needs_you',
          status_since: agoUs(1),
          last_event_at: agoUs(1),
          title: 'Vault backup PR',
          attentions: [
            {
              request: { type: 'question', origin: 'ask_user_question', question: 'Merge it?' },
              since: agoUs(1),
              agent_id: null,
              mcp_server: null,
            },
          ],
        }),
      ],
    });
    await flushPromises();

    expect(chipCount(view, 'needs_you')).toBe(3);
    expect(chipCount(view, 'idle')).toBe(2);
    expect(chipCount(view, 'all')).toBe(10);
    expect(titles(view)).toEqual(['Stream review', 'Hook helper', 'Vault backup PR']);
    expect(rows(view)[2]!.find('[data-test="agent-row-preview"]').text()).toBe('Merge it?');
  });

  it('says so when a chip has nothing, and when there is no session at all', async () => {
    const { view } = await render('/agents', [summary('only', { status: 'working' })]);
    await chip(view, 'needs_you').trigger('click');
    expect(view.find('[data-test="agents-empty"]').text()).toContain('Nothing needs you');

    wrapper?.unmount();
    const { view: none } = await render('/agents', []);
    expect(none.find('[data-test="agents-live"]').text()).toBe('0 live');
    expect(none.find('[data-test="agents-empty"]').text()).toContain('No sessions yet');
  });

  it('says why when the sessions cannot be read', async () => {
    mockBackend([], { kind: 'storage', message: 'disk I/O error' });
    const router = createAppRouter(createMemoryHistory());
    await router.push('/agents');
    wrapper = mount(
      { render: () => h(RouterView) },
      {
        attachTo: document.body,
        global: { plugins: [router] },
      },
    );
    await flushPromises();

    expect(wrapper.find('[data-test="agents-error"]').text()).toBe(
      'Sessions could not be read: disk I/O error',
    );
    expect(wrapper.find('[data-test="filter-chips"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="agents-live"]').exists()).toBe(false);
  });

  describe('while the pointer or focus is in the list (PRD 07 FR-8)', () => {
    const fresh = summary('fresh', {
      status: 'working',
      status_since: agoUs(0),
      title: 'Fresh turn',
    });

    beforeEach(() => {
      vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
    });

    afterEach(() => {
      vi.useRealTimers();
    });

    it('keeps rows in place, marks a row that left, and adds new rows at the end', async () => {
      const { view } = await render('/agents');
      await chip(view, 'working').trigger('click');
      const list = view.find('[data-test="agents-list"]');
      await list.trigger('pointerenter');

      await events.sessionsChanged.emit({ sessions: [socketIdle(), fresh] });
      await flushPromises();

      expect(titles(view)).toEqual([
        'Restore fixes',
        'Socket server',
        'Schema tests',
        'Fresh turn',
      ]);
      const left = rowNamed(view, 'Socket server');
      expect(left.attributes('data-left')).toBe('true');
      expect(left.find('[data-test="agent-row-left"]').text()).toContain('Left');
      // It shows its session as it now is.
      expect(left.find('[data-test="agent-row-status"]').text()).toBe('Idle');
      expect(chipCount(view, 'working')).toBe(3);

      await list.trigger('pointerleave');
      await flushPromises();
      expect(titles(view)).toEqual(['Restore fixes', 'Schema tests', 'Fresh turn']);
      expect(view.find('[data-left]').exists()).toBe(false);
    });

    it('shows the chip’s rows in order at once when a chip is picked', async () => {
      const { view } = await render('/agents');
      await chip(view, 'working').trigger('click');
      await view.find('[data-test="agents-list"]').trigger('pointerenter');
      await events.sessionsChanged.emit({ sessions: [socketIdle()] });
      await flushPromises();
      expect(rows(view)).toHaveLength(3);

      await chip(view, 'idle').trigger('click');
      expect(rows(view)).toHaveLength(chipCount(view, 'idle'));
      // In Idle's order: the most recent first.
      expect(titles(view)[0]).toBe('Socket server');
    });

    it('keeps the Unread chip in place while focus is on it, then hands focus on', async () => {
      const { view } = await render('/agents');
      const unread = view.find<HTMLButtonElement>('[data-chip="unread"]');
      unread.element.focus();
      await unread.trigger('focusin');

      // Read elsewhere (Home, the popover): the chip stays, at zero, while focus is on it.
      await events.sessionsChanged.emit({
        sessions: [
          { ...agentsFixture().find((session) => session.key.id === 'o-unread')!, unread: false },
        ],
      });
      await flushPromises();
      expect(chipCount(view, 'unread')).toBe(0);
      expect(document.activeElement).toBe(chip(view, 'unread').element);

      // The hold lets go: the chip goes, and focus moves to the chip in its place.
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(chip(view, 'unread').exists()).toBe(false);
      expect(document.activeElement).toBe(chip(view, 'idle').element);
    });

    it('moves focus to the row in a left row’s place, then to the heading', async () => {
      const { view } = await render('/agents');
      await chip(view, 'working').trigger('click');
      const socket = rowNamed(view, 'Socket server');
      socket.element.focus();
      await socket.trigger('focusin');

      // Left, but held in place while focus is on it.
      await events.sessionsChanged.emit({ sessions: [socketIdle()] });
      await flushPromises();
      expect(titles(view)).toEqual(['Restore fixes', 'Socket server', 'Schema tests']);
      expect(document.activeElement).toBe(socket.element);

      // The hold lets go: the row goes and focus moves to the row now in its place.
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(titles(view)).toEqual(['Restore fixes', 'Schema tests']);
      expect(document.activeElement).toBe(rowNamed(view, 'Schema tests').element);

      // Every row goes: focus moves to the heading.
      await rowNamed(view, 'Schema tests').trigger('focusin');
      await events.sessionsRemoved.emit({
        sessions: ['a-work-old', 'a-work-new'].map((id) => ({ source: 'claude-code', id })),
      });
      vi.advanceTimersByTime(HOLD_MAX_MS + 1000);
      await flushPromises();
      expect(rows(view)).toHaveLength(0);
      expect(document.activeElement).toBe(view.find('#agents-heading').element);
    });
  });

  describe('Unread (PRD 08 FR-2a)', () => {
    const UNREAD = sessionPath('opencode', 'o-unread');

    it('counts the Unread chip apart from Idle, and shows its rows', async () => {
      const { view } = await render('/agents');

      await chip(view, 'unread').trigger('click');
      expect(chipCount(view, 'unread')).toBe(1);
      expect(titles(view)).toEqual(['Tidy the stories']);
      expect(rows(view)[0]!.attributes('data-status')).toBe('unread');
      await chip(view, 'idle').trigger('click');
      expect(titles(view)).not.toContain('Tidy the stories');
      expect(rows(view)).toHaveLength(chipCount(view, 'idle'));
    });

    it('marks a session seen when its conversation opens, and clears Unread', async () => {
      const { view } = await render('/agents');
      expect(marked).toEqual([]);

      await rowNamed(view, 'Tidy the stories').trigger('click');
      await flushPromises();

      expect(marked).toEqual([{ id: 'o-unread', through: unreadMessageAt() }]);
      expect(rowNamed(view, 'Tidy the stories').attributes('data-status')).toBe('idle');
      // Nothing is unread now: the chip goes, and the header has no Mark as read.
      expect(chip(view, 'unread').exists()).toBe(false);
      expect(chipCount(view, 'idle')).toBe(4);
      expect(view.find('[data-test="conversation-status"]').attributes('data-status')).toBe('idle');
      expect(view.find('[data-test="mark-read"]').exists()).toBe(false);
    });

    it('keeps the Unread chip while it is in effect, saying nothing is unread', async () => {
      const { view, router } = await render('/agents');
      await chip(view, 'unread').trigger('click');

      await router.push(UNREAD);
      await flushPromises();
      // The row read while the pointer or focus is away from the list: it goes.
      expect(chip(view, 'unread').attributes('aria-pressed')).toBe('true');
      expect(chipCount(view, 'unread')).toBe(0);
      expect(view.find('[data-test="agents-empty"]').text()).toContain('Nothing unread');
    });

    it('marks a newer message seen while the conversation stays open', async () => {
      await render(UNREAD);
      expect(marked).toEqual([{ id: 'o-unread', through: unreadMessageAt() }]);

      const newer = agoUs(5);
      await events.sessionsChanged.emit({
        sessions: [
          {
            ...agentsFixture().find((session) => session.key.id === 'o-unread')!,
            last_message_at: newer,
          },
        ],
      });
      await flushPromises();

      expect(marked).toEqual([
        { id: 'o-unread', through: unreadMessageAt() },
        { id: 'o-unread', through: newer },
      ]);
    });

    it('marks nothing while the window is hidden, and marks it once shown', async () => {
      setVisible(false);
      const { view } = await render(UNREAD);

      expect(marked).toEqual([]);
      expect(view.find('[data-test="conversation-status"]').text()).toMatch(/^Unread/);

      setVisible(true);
      await flushPromises();
      expect(marked).toEqual([{ id: 'o-unread', through: unreadMessageAt() }]);
      expect(view.find('[data-test="conversation-status"]').text()).toMatch(/^Idle/);
    });

    it('marks it read with Mark as read in the header, and keeps focus there', async () => {
      setVisible(false);
      const { view } = await render(UNREAD);
      const header = view.find('[data-test="conversation-header"]');
      expect(header.find('[data-test="tool-tag-text"]').text()).toBe('OpenCode');
      expect(header.find('[data-test="conversation-launcher"]').text()).toContain('Ghostty');
      const button = header.find<HTMLElement>('[data-test="mark-read"]');
      expect(button.attributes('aria-label')).toBe('Mark as read: Tidy the stories');

      button.element.focus();
      await button.trigger('click');
      await flushPromises();

      expect(marked).toEqual([{ id: 'o-unread', through: unreadMessageAt() }]);
      expect(view.find('[data-test="mark-read"]').exists()).toBe(false);
      expect(rowNamed(view, 'Tidy the stories').attributes('data-status')).toBe('idle');
      expect(document.activeElement).toBe(view.find('#conversation-heading').element);
    });

    it('says why when marking fails, and Mark as read tries again', async () => {
      markError = { kind: 'storage', message: 'database is locked' };
      const { view } = await render(UNREAD);

      expect(view.find('[data-test="mark-read-error"]').text()).toBe(
        'The session could not be marked read: database is locked',
      );
      // Asked once for that message, not again at every update.
      expect(marked).toHaveLength(1);

      markError = null;
      await view.find('[data-test="mark-read"]').trigger('click');
      await flushPromises();
      expect(marked).toHaveLength(2);
      expect(view.find('[data-test="mark-read-error"]').exists()).toBe(false);
      expect(view.find('[data-test="mark-read"]').exists()).toBe(false);
    });

    it('marks a session again when it opens again after marking failed', async () => {
      markError = { kind: 'storage', message: 'database is locked' };
      const { view, router } = await render(UNREAD);
      expect(marked).toHaveLength(1);

      await router.push(sessionPath('claude-code', 'g-idle'));
      await flushPromises();
      markError = null;
      await router.push(UNREAD);
      await flushPromises();

      expect(marked).toEqual([
        { id: 'o-unread', through: unreadMessageAt() },
        { id: 'o-unread', through: unreadMessageAt() },
      ]);
      expect(view.find('[data-test="mark-read-error"]').exists()).toBe(false);
      expect(rowNamed(view, 'Tidy the stories').attributes('data-status')).toBe('idle');
    });

    it('does not mark a session that is not Unread', async () => {
      await render(sessionPath('claude-code', 'g-idle'));
      expect(marked).toEqual([]);
    });
  });

  describe('what the open session waits on (PRD 08 FR-5, CNV-5)', () => {
    const PERM = sessionPath('claude-code', 'a-perm');

    it('shows the wait after the conversation, and allows it once from there (RPL-2b)', async () => {
      held = [holding(fixtureOf('a-perm').attentions[0]!)];
      const { view } = await render(PERM);
      const [card] = pending(view);
      expect(card?.attributes('data-kind')).toBe('permission');
      expect(card?.find('[data-test="pending-ask-asker"]').text()).toBe('Claude is asking');
      expect(card?.find('[data-test="pending-ask-ask"]').text()).toBe('Wants to run Bash');
      expect(card?.find('[data-test="pending-ask-summary"]').text()).toContain('cargo add serde');
      const actions = card?.findAll('[data-test="pending-ask-action"]') ?? [];
      expect(actions.map((action) => action.text())).toEqual(['Allow once', 'Deny']);
      expect(actions.every((action) => action.attributes('aria-disabled') === undefined)).toBe(
        true,
      );
      expect(card?.find('[data-test="pending-ask-note"]').text()).toBe(
        'Also asking in the session',
      );
      await actions[0]!.trigger('click');
      await flushPromises();
      expect(decided).toEqual([
        { id: 'request-main', wait: fixtureOf('a-perm').attentions[0]!.since, choice: 'allow' },
      ]);
      expect(card?.find('[data-test="pending-ask-decided"]').text()).toBe('Allowed');
    });

    it('says where to answer a permission Nakama does not hold', async () => {
      const { view } = await render(PERM);
      const [card] = pending(view);
      expect(card?.findAll('[data-test="pending-ask-action"]')).toHaveLength(0);
      expect(card?.find('[data-test="pending-ask-note"]').text()).toBe(
        'Answer in Claude Desktop. Nakama is not holding this request.',
      );
    });

    it('appears and resolves with the session’s attention events', async () => {
      const { view } = await render(PERM);
      expect(pending(view)).toHaveLength(1);

      // Answered: the session works again, and the card goes.
      await events.sessionsChanged.emit({
        sessions: [
          {
            ...fixtureOf('a-perm'),
            status: 'working',
            status_since: agoUs(1),
            attention: null,
            attentions: [],
            last_event_kind: 'attention.resolved',
          },
        ],
      });
      await flushPromises();
      expect(view.find('[data-test="conversation-pending"]').exists()).toBe(false);

      // A question, then a sub-agent's permission beside it: a card for each, oldest first.
      const question: Attention = {
        request: {
          type: 'question',
          origin: 'ask_user_question',
          question: 'Which name?',
          options: [{ label: 'Short' }, { label: 'Long' }],
        },
        since: agoUs(20),
        agent_id: null,
        mcp_server: null,
      };
      const subAgent: Attention = {
        request: { type: 'permission', tool_name: 'Edit', summary: 'src/lib.rs' },
        since: agoUs(5),
        agent_id: 'agent-1',
        mcp_server: null,
      };
      await events.sessionsChanged.emit({
        sessions: [
          {
            ...fixtureOf('a-perm'),
            status: 'needs_you',
            attention: question,
            attentions: [question, subAgent],
            last_event_kind: 'attention.requested',
          },
        ],
      });
      await flushPromises();
      expect(pending(view).map((card) => card.attributes('data-kind'))).toEqual([
        'question',
        'permission',
      ]);
      expect(
        pending(view).map((card) => card.find('[data-test="pending-ask-asker"]').text()),
      ).toEqual(['Claude is asking', 'A sub-agent is asking']);
      expect(
        pending(view)[0]
          ?.findAll('[data-test="pending-ask-action"]')
          .map((action) => action.text()),
      ).toEqual(['Short', 'Long']);
    });

    it('keeps keyboard focus when the focused card goes', async () => {
      const { view } = await render(PERM);
      const permission = fixtureOf('a-perm').attentions[0]!;
      const later: Attention = {
        request: { type: 'permission', tool_name: 'Edit', summary: 'src/lib.rs' },
        since: agoUs(5),
        agent_id: 'agent-1',
        mcp_server: null,
      };
      const send = async (attentions: Attention[]) => {
        await events.sessionsChanged.emit({
          sessions: [
            {
              ...fixtureOf('a-perm'),
              status: attentions.length > 0 ? 'needs_you' : 'working',
              attention: attentions[0] ?? null,
              attentions,
            },
          ],
        });
        await flushPromises();
      };
      // Nakama holds only the first request, so the card after it has no control.
      held = [holding(permission)];
      await events.pendingPermissionsChanged.emit({ pending: held, decided: [] });

      await send([permission, later]);
      pending(view)[0]?.find<HTMLElement>('button').element.focus();
      // The first wait is answered: focus moves to the card now in its place, itself.
      await send([later]);
      expect(pending(view)).toHaveLength(1);
      expect(pending(view)[0]?.find('button').exists()).toBe(false);
      expect(document.activeElement).toBe(pending(view)[0]?.element);

      // The last one too: focus moves to the conversation.
      await send([]);
      const conversation = view.find('[data-test="conversation"]').element;
      expect(document.activeElement).not.toBe(document.body);
      expect(conversation.contains(document.activeElement)).toBe(true);
    });

    it(
      'has no accessibility violations',
      async () => {
        const { view } = await render(PERM);
        expect(pending(view)).toHaveLength(1);
        expect(await axeViolations(rootElement(view))).toEqual([]);
      },
      AXE_TIMEOUT_MS,
    );
  });

  describe('the header and details rail (PRD 08 FR-9, FR-10)', () => {
    const DESKTOP = sessionPath('claude-code', 'a-perm');

    it('heads the conversation with title, project, launcher, mode and the status pill', async () => {
      const { view } = await render(DESKTOP);
      const header = view.find('[data-test="conversation-header"]');

      expect(header.find('[data-test="conversation-title"]').text()).toBe('Hook helper');
      expect(header.find('[data-test="conversation-project"]').text()).toBe('alpha');
      expect(header.find('[data-test="conversation-launcher"]').text()).toContain('Claude Desktop');
      expect(header.find('[data-test="conversation-mode"]').text()).toContain('auto mode');
      const pill = header.find('[data-test="conversation-status"]');
      expect(pill.attributes('data-status')).toBe('needs_you');
      expect(pill.text()).toMatch(/^Needs you · /);
    });

    it('lists the session’s facts from its summary', async () => {
      const { view } = await render(DESKTOP);

      expect(rail(view).attributes('aria-label')).toBe('Session details');
      expect(railValue(view, 'state')).toMatch(/^Needs you · /);
      expect(railValue(view, 'launcher')).toBe('Claude Desktop');
      // No home folder in this test: the path shows in full.
      expect(railValue(view, 'directory')).toBe('/Users/dev/work/alpha');
      expect(railValue(view, 'mode')).toBe('auto · high effort');
      expect(railValue(view, 'process')).toBe(`PID ${DESKTOP_PID} · alive`);
      expect(railValue(view, 'started')).not.toBe('');
    });

    it('shows the plan with its progress, and says when there is none', async () => {
      const { view, router } = await render(DESKTOP);
      const plan = rail(view).find('[data-test="rail-plan"]');

      expect(plan.find('h2').text()).toBe('Plan · step 2 of 4');
      expect(
        plan.findAll('[data-test="plan-step"]').map((step) => step.attributes('data-state')),
      ).toEqual(['done', 'current', 'next', 'next']);

      await router.push(sessionPath('claude-code', 'g-idle'));
      await flushPromises();
      const none = rail(view).find('[data-test="rail-plan"]');
      expect(none.find('h2').text()).toBe('Plan');
      expect(none.find('[data-test="rail-no-plan"]').text()).toContain('No plan shared');
    });

    it('shows the plan the transcript leaves over the one the hooks reported', async () => {
      // The hooks of the newest `update_plan` calls never reached Nakama: the summary still has
      // an older plan, at step 2 of 4. The transcript has three steps, all done.
      const { view } = await render(DESKTOP);
      const heading = () => rail(view).find('[data-test="rail-plan"] h2').text();
      expect(heading()).toBe('Plan · step 2 of 4');
      const conversation = openedConversation;
      if (conversation === null) throw new Error('no conversation was opened');
      const steps = ['Restart', 'Send', 'Walk through'].map((content) => ({
        content,
        status: 'completed' as const,
      }));
      const changes: ConversationChange[] = [
        { event: 'reset' },
        { event: 'meta', meta: { queued: [], plan: { steps } } },
      ];
      for (const change of changes) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- in order, as the backend sends them
        await events.conversationChanged.emit({ conversation, change });
      }
      await flushPromises();
      // Not before the transcript is all read: an older plan may still be ahead of the newest.
      expect(heading()).toBe('Plan · step 2 of 4');

      await events.conversationChanged.emit({
        conversation,
        change: { event: 'loaded', stats: CLEAN_STATS },
      });
      await flushPromises();
      expect(heading()).toBe('Plan · all 3 done');

      // A transcript that can no longer be read says nothing current: the hooks' plan is back.
      await events.conversationChanged.emit({
        conversation,
        change: { event: 'unavailable', reason: 'missing' },
      });
      await flushPromises();
      expect(heading()).toBe('Plan · step 2 of 4');
    });

    it('keeps the plan the hooks reported when it is newer than the transcript’s', async () => {
      // Claude Code's `TodoWrite` reaches the rail through the hooks only: a newer one there wins
      // over an older `update_plan` in the transcript.
      const session = agentsFixture().find((each) => each.key.id === 'a-perm')!;
      const { view } = await render(DESKTOP);
      const heading = () => rail(view).find('[data-test="rail-plan"] h2').text();
      const conversation = openedConversation;
      if (conversation === null) throw new Error('no conversation was opened');
      const atMs = Date.parse('2026-12-04T11:47:00.000Z');
      await events.sessionsChanged.emit({
        sessions: [{ ...session, plan_at: (atMs + 60_000) * 1000 }],
      });
      const steps = [{ content: 'Older', status: 'in_progress' as const }];
      const changes: ConversationChange[] = [
        { event: 'reset' },
        { event: 'meta', meta: { queued: [], plan: { steps }, plan_at_ms: atMs } },
        { event: 'loaded', stats: CLEAN_STATS },
      ];
      for (const change of changes) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- in order, as the backend sends them
        await events.conversationChanged.emit({ conversation, change });
      }
      await flushPromises();
      expect(heading()).toBe('Plan · step 2 of 4');
    });

    it('follows the plan as it advances', async () => {
      const { view } = await render(DESKTOP);
      const session = agentsFixture().find((each) => each.key.id === 'a-perm')!;
      await events.sessionsChanged.emit({
        sessions: [
          {
            ...session,
            plan: {
              steps: session.plan!.steps.map((step, index) => ({
                content: step.content,
                status: index < 2 ? 'completed' : index === 2 ? 'in_progress' : 'pending',
              })),
            },
          },
        ],
      });
      await flushPromises();
      expect(rail(view).find('[data-test="rail-plan"] h2').text()).toBe('Plan · step 3 of 4');
    });

    it('keeps a designed slot for the session’s usage', async () => {
      const { view } = await render(DESKTOP);
      const usage = rail(view).find('[data-test="rail-usage"]');
      expect(usage.find('h2').text()).toBe('Session usage');
      expect(usage.findAll('[data-test="stat-tile"]').map((tile) => tile.text())).toEqual([
        'Tokens—not available',
        'API-equivalent—not available',
      ]);
    });

    it('reveals the transcript by the session’s key, and says why when it cannot (AC-7)', async () => {
      const { view } = await render(DESKTOP);
      const button = view.find('[data-test="reveal-transcript"]');
      expect(button.text()).toBe('Reveal transcript in Finder');
      expect(button.attributes('aria-disabled')).toBeUndefined();

      await button.trigger('click');
      await flushPromises();
      expect(revealed).toEqual(['a-perm']);
      expect(view.find('[data-test="reveal-error"]').exists()).toBe(false);

      revealError = { kind: 'missing', path: '/gone.jsonl' };
      await button.trigger('click');
      await flushPromises();
      expect(view.find('[data-test="reveal-error"]').text()).toBe(
        'The transcript file is not there any more.',
      );
    });

    it('does not show a failed reveal on the session opened meanwhile', async () => {
      const { view, router } = await render(DESKTOP);
      const gate = Promise.withResolvers<void>();
      revealGate = gate.promise;
      revealError = { kind: 'missing', path: '/gone.jsonl' };
      await view.find('[data-test="reveal-transcript"]').trigger('click');

      await router.push(sessionPath('claude-code', 'g-idle'));
      await flushPromises();
      gate.resolve();
      await flushPromises();

      expect(revealed).toEqual(['a-perm']);
      expect(view.find('[data-test="reveal-error"]').exists()).toBe(false);
    });

    it('offers no reveal for a session that reported no transcript', async () => {
      const { view } = await render(sessionPath('claude-code', 'g-idle'));
      const button = view.find('[data-test="reveal-transcript"]');

      expect(button.attributes('aria-disabled')).toBe('true');
      expect(view.find(`#${button.attributes('aria-describedby')}`).text()).toBe(
        'This session reported no transcript file.',
      );
      await button.trigger('click');
      await flushPromises();
      expect(revealed).toEqual([]);
    });

    it('shows no rail without a session', async () => {
      const { view } = await render('/agents');
      expect(rail(view).exists()).toBe(false);
    });
  });

  describe('the panels beside the conversation (CNV-7)', () => {
    const OPEN = sessionPath('claude-code', 'a-perm');
    it('names each toggle by what it does, and points it at its panel while it shows', async () => {
      const { view } = await render(OPEN);

      expect(nameOf(listToggle(view))).toBe('Hide session list');
      expect(listToggle(view).attributes('aria-keyshortcuts')).toBe('Control+Meta+S');
      expect(view.find(`#${listToggle(view).attributes('aria-controls')}`).exists()).toBe(true);
      expect(nameOf(railToggle(view))).toBe('Hide details');
      expect(
        view
          .find(`#${railToggle(view).attributes('aria-controls')}`)
          .find('[data-test="details-rail"]')
          .exists(),
      ).toBe(true);
    });

    it('hides the session list beside the conversation and remembers it', async () => {
      const { view, router } = await render(OPEN);
      expect(listShown(view)).toBe(true);

      await listToggle(view).trigger('click');
      expect(listShown(view)).toBe(false);
      expect(nameOf(listToggle(view))).toBe('Show session list');
      expect(listToggle(view).attributes('aria-controls')).toBeUndefined();
      expect(localStorage.getItem(STORAGE_KEYS.agentsListHidden)).toBe('true');

      // With no conversation open there is nothing to give the room to: the list shows.
      await router.push('/agents');
      await flushPromises();
      expect(listShown(view)).toBe(true);
      expect(listToggle(view).exists()).toBe(false);

      await router.push(OPEN);
      await flushPromises();
      expect(listShown(view)).toBe(false);
      await listToggle(view).trigger('click');
      expect(listShown(view)).toBe(true);
      expect(localStorage.getItem(STORAGE_KEYS.agentsListHidden)).toBe('false');
    });

    it('toggles the list with ⌃⌘S, handing focus in it to its toggle', async () => {
      const { view } = await render(OPEN);
      selectedRows(view)[0]!.element.focus();

      shortcut();
      await flushPromises();
      expect(listShown(view)).toBe(false);
      expect(document.activeElement).toBe(listToggle(view).element);

      shortcut();
      await flushPromises();
      expect(listShown(view)).toBe(true);
    });

    it('leaves ⌃⌘S alone while no conversation is open', async () => {
      const { view } = await render('/agents');
      const event = new KeyboardEvent('keydown', {
        key: 's',
        code: 'KeyS',
        ctrlKey: true,
        metaKey: true,
        cancelable: true,
      });
      window.dispatchEvent(event);
      await flushPromises();
      expect(event.defaultPrevented).toBe(false);
      expect(listShown(view)).toBe(true);
      expect(localStorage.getItem(STORAGE_KEYS.agentsListHidden)).toBeNull();
    });

    it('closes and opens the rail beside the conversation on a wide window, remembering it', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH + 200);
      const { view } = await render(OPEN);
      expect(railPlace(view)).toBe('beside');

      await railToggle(view).trigger('click');
      expect(railPlace(view)).toBe('closed');
      expect(rail(view).exists()).toBe(false);
      expect(nameOf(railToggle(view))).toBe('Show details');
      expect(localStorage.getItem(STORAGE_KEYS.agentsRailOpen)).toBe('false');

      await railToggle(view).trigger('click');
      expect(railPlace(view)).toBe('beside');
      expect(localStorage.getItem(STORAGE_KEYS.agentsRailOpen)).toBe('true');
    });

    it('opens with the panels as they were left', async () => {
      localStorage.setItem(STORAGE_KEYS.agentsListHidden, 'true');
      localStorage.setItem(STORAGE_KEYS.agentsRailOpen, 'false');
      const { view } = await render(OPEN);

      expect(listShown(view)).toBe(false);
      expect(railPlace(view)).toBe('closed');
    });

    it('opens the rail over the conversation on a narrow window: closed at first, not remembered', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH - 80);
      const { view } = await render(OPEN);
      expect(railPlace(view)).toBe('closed');

      await railToggle(view).trigger('click');
      await flushPromises();
      expect(railPlace(view)).toBe('over');
      const panel = view.find<HTMLElement>('[data-agents-part="rail"]');
      expect(panel.classes()).toContain('agents-rail--over');
      expect(document.activeElement).toBe(panel.element);
      expect(localStorage.getItem(STORAGE_KEYS.agentsRailOpen)).toBeNull();

      // Escape closes it, and focus goes back to its toggle.
      await panel.trigger('keydown', { key: 'Escape' });
      await flushPromises();
      expect(railPlace(view)).toBe('closed');
      expect(document.activeElement).toBe(railToggle(view).element);
    });

    it('keeps what the overlaid rail covers out of reach, and closes it on Escape from anywhere', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH - 80);
      const { view } = await render(OPEN);
      const conversation = view.find<HTMLElement>('[data-test="agents-conversation"]');
      expect(conversation.attributes('inert')).toBeUndefined();

      await railToggle(view).trigger('click');
      await flushPromises();
      // Inert under the rail: neither Tab (Shift+Tab from the rail) nor the pointer reaches it.
      expect(conversation.element.inert).toBe(true);

      // Escape with focus outside the rail (back on its toggle) still closes it.
      railToggle(view).element.focus();
      await railToggle(view).trigger('keydown', { key: 'Escape' });
      await flushPromises();
      expect(railPlace(view)).toBe('closed');
      expect(conversation.element.inert).toBe(false);
      expect(document.activeElement).toBe(railToggle(view).element);
    });

    it('closes the overlaid rail on Escape with focus on the body, after a click on the conversation', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH - 80);
      const { view } = await render(OPEN);
      await railToggle(view).trigger('click');
      await flushPromises();
      expect(railPlace(view)).toBe('over');

      // A click on the inert conversation leaves focus on the body, outside the screen.
      const focused = document.activeElement;
      if (focused instanceof HTMLElement) focused.blur();
      expect(document.activeElement).toBe(document.body);
      expect(escape()).toBe(true);
      await flushPromises();
      expect(railPlace(view)).toBe('closed');
      expect(view.find<HTMLElement>('[data-test="agents-conversation"]').element.inert).toBe(false);
    });

    it('leaves Escape to a dialog or menu, and to whatever already took it', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH - 80);
      const { view } = await render(OPEN);
      await railToggle(view).trigger('click');
      await flushPromises();

      for (const role of ['dialog', 'menu', 'listbox']) {
        const owner = document.createElement('div');
        owner.setAttribute('role', role);
        const inside = document.createElement('button');
        owner.append(inside);
        document.body.append(owner);
        expect(escape(inside)).toBe(false);
        owner.remove();
      }
      const dialog = document.createElement('dialog');
      document.body.append(dialog);
      expect(escape(dialog)).toBe(false);
      dialog.remove();

      // Something earlier (a tooltip) took this Escape.
      const taken = new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      });
      taken.preventDefault();
      document.body.dispatchEvent(taken);
      await flushPromises();
      expect(railPlace(view)).toBe('over');
    });

    it('leaves the conversation usable beside a wide rail, and Escape alone there', async () => {
      mainArea(RAIL_INLINE_MIN_WIDTH + 200);
      const { view } = await render(OPEN);
      expect(railPlace(view)).toBe('beside');
      expect(view.find<HTMLElement>('[data-test="agents-conversation"]').element.inert).toBe(false);
      expect(escape()).toBe(false);
      await flushPromises();
      expect(railPlace(view)).toBe('beside');
    });

    it('never puts the rail under the conversation: it is beside it or over it', async () => {
      for (const width of [RAIL_INLINE_MIN_WIDTH + 200, RAIL_INLINE_MIN_WIDTH - 80, 560]) {
        mainArea(width);
        // oxlint-disable-next-line no-await-in-loop -- one screen at a time
        const { view } = await render(OPEN);
        if (railPlace(view) === 'closed') {
          // oxlint-disable-next-line no-await-in-loop -- one screen at a time
          await railToggle(view).trigger('click');
        }
        expect(['beside', 'over']).toContain(railPlace(view));
        // The rail is the conversation's sibling, in the same row under the header.
        const body = view.find('.agents-body').element;
        expect(view.find('[data-agents-part="rail"]').element.parentElement).toBe(body);
        wrapper?.unmount();
        wrapper = null;
        vi.restoreAllMocks();
        clearMocks();
      }
    });
  });

  it(
    'has no axe violations, with a session selected',
    async () => {
      const { view } = await render(sessionPath('claude-code', 'a-perm'));
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it(
    'has no axe violations, with an Unread session open',
    async () => {
      setVisible(false);
      const { view } = await render(sessionPath('opencode', 'o-unread'));
      expect(view.find('[data-test="mark-read"]').exists()).toBe(true);
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );
});
