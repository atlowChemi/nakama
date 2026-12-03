import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { h } from 'vue';
import { createMemoryHistory, type Router, RouterView } from 'vue-router';

import { events, type SessionSummary } from '../../bindings';
import { createAppRouter, sessionPath } from '../../shell/router';
import { agoUs, summary } from '../home/fixtures';
import { agentsFixture } from './fixtures';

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

const rows = (view: VueWrapper) => view.findAll('[data-test="agent-row"]');
const titles = (view: VueWrapper) =>
  rows(view).map((row) => row.find('[data-test="agent-row-title"]').text());
const chip = (view: VueWrapper, id: string) =>
  view.find(`[data-test="filter-chip"][data-chip="${id}"]`);
const chipCount = (view: VueWrapper, id: string) =>
  Number(chip(view, id).find('[data-test="filter-chip-count"]').text());
const selectedRows = (view: VueWrapper) =>
  rows(view).filter((row) => row.attributes('aria-current') === 'page');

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
    ]);

    for (const id of ['needs_you', 'working', 'idle', 'all']) {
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

  it(
    'has no axe violations, with a session selected',
    async () => {
      const { view } = await render(sessionPath('claude-code', 'a-perm'));
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );
});
