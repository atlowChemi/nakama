import { HOLD_MAX_MS } from '@nakama/ui/focus/useHold';
import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { h } from 'vue';
import { createMemoryHistory, type Router, RouterView } from 'vue-router';

import { events, type SessionSummary } from '../../bindings';
import { createAppRouter, sessionPath } from '../../shell/router';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import { agentsFixture } from './fixtures';
import { ENDED_PAGE } from './list';

let wrapper: VueWrapper | null = null;

/** Mocks the backend: `list_sessions` answers `sessions`, or rejects with `error`. */
function mockBackend(sessions: SessionSummary[], error?: { kind: 'storage'; message: string }) {
  mockIPC(
    (cmd) => {
      if (cmd === 'list_sessions') {
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        if (error) throw error;
        return sessions;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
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
  resetTooltips();
  clearMocks();
});

describe('the Agents screen', () => {
  it('shows as many rows as each chip counts (PRD 08 AC-5)', async () => {
    const { view } = await render('/agents');

    expect(view.find('h1').text()).toBe('Agents');
    expect(view.find('[data-test="agents-live"]').text()).toBe('9 live');
    expect(view.findAll('[data-test="filter-chip"]').map((element) => element.text())).toEqual([
      'All 10',
      'Needs you 2',
      'Working 3',
      'Idle 4',
      'Ended 1',
    ]);

    for (const id of ['needs_you', 'working', 'idle', 'ended', 'all']) {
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
    expect(chipCount(view, 'idle')).toBe(3);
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
      // In Idle's order: Unread first, then the most recent.
      expect(titles(view).slice(0, 2)).toEqual(['Tidy the stories', 'Socket server']);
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

  it(
    'has no axe violations, with a session selected',
    async () => {
      const { view } = await render(sessionPath('claude-code', 'a-perm'));
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );
});
