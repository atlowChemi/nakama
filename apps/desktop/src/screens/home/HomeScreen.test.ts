import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';

import { events, type SessionSummary } from '../../bindings';
import { resetTooltips } from '../../components/tooltip/controller';
import { axeViolations } from '../../test-utils/axe';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import HomeScreen from './HomeScreen.vue';
import type { ConnectionState } from './projects';
import { dayStartUs } from './summary';

let listed: SessionSummary[] = [];
let listCalls = 0;
let wrapper: VueWrapper | null = null;

function mockBackend(): void {
  mockIPC(
    (cmd) => {
      if (cmd === 'list_sessions') {
        listCalls += 1;
        return listed;
      }
      if (cmd === 'plugin:path|resolve_directory') return HOME;
      return undefined;
    },
    { shouldMockEvents: true },
  );
}

let connects = 0;

let connection: ConnectionState = 'connected';

/** Home inside a `<main>`, as the shell renders it, so axe can check landmarks (`region`). */
const Page = defineComponent({
  render: () =>
    h('main', [
      h(HomeScreen, {
        connection,
        onConnect: () => {
          connects += 1;
        },
      }),
    ]),
});

async function render(state: ConnectionState = 'connected'): Promise<VueWrapper> {
  connection = state;
  wrapper = mount(Page, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

interface Card {
  label: string;
  figure: string;
  sub: string;
}

function card(view: VueWrapper, name: string): Card {
  const found = view.find(`[data-test="count-${name}"]`);
  return {
    label: found.find('[data-test="count-label"]').text(),
    figure: found.find('[data-test="count-figure"]').text(),
    // Visible text only: the relative time's spoken form is for screen readers.
    sub: Array.from(found.find('[data-test="count-sub"]').element.childNodes)
      .map((node) =>
        node instanceof HTMLElement
          ? (node.querySelector('[aria-hidden="true"]')?.textContent ?? node.textContent)
          : node.textContent,
      )
      .join('')
      // The sub-line keeps each "·" off the start of a line with a no-break space.
      .replaceAll('\u00a0', ' ')
      .trim(),
  };
}

const line = (view: VueWrapper) => view.find('[data-test="home-line"]').text();

describe('HomeScreen header and counts', () => {
  beforeEach(() => {
    // Ended a minute ago: today in every time zone.
    listed = [
      ...fixture().filter((session) => session.status !== 'ended'),
      summary('ended-now', { status: 'ended', status_since: agoUs(60) }),
      summary('ended-yesterday', { status: 'ended', status_since: dayStartUs(NOW_MS) - 1 }),
    ];
    listCalls = 0;
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    vi.useRealTimers();
  });

  it('shows the title, the summary line and the counts from the fixture (AC-1)', async () => {
    mockBackend();
    const view = await render();

    expect(view.find('h1').text()).toBe('Home');
    expect(line(view)).toBe('2 sessions need you · 3 working · 3 idle, across 4 projects');
    expect(card(view, 'needs-you')).toEqual({
      label: 'Needs you',
      figure: '2',
      sub: 'longest 12m',
    });
    expect(card(view, 'working')).toEqual({
      label: 'Working',
      figure: '3',
      sub: '1 session running tests · 1 session editing',
    });
    expect(card(view, 'idle')).toEqual({ label: 'Idle', figure: '3', sub: '1 ended today' });
    // A wrapped sub-line never starts with "·": a no-break space keeps it on the line before.
    expect(view.find('[data-test="count-working"] [data-test="count-sub"]').text()).toBe(
      '1 session running tests\u00a0· 1 session editing',
    );
    // The longest wait is spoken in full.
    expect(view.find('[data-test="count-needs-you"] .visually-hidden').text()).toBe('12 minutes');
  });

  it('reads the sessions once for the whole screen', async () => {
    mockBackend();
    await render();
    expect(listCalls).toBe(1);
  });

  it('leaves out sections that have no data yet: search and usage (AC-4)', async () => {
    mockBackend();
    const view = await render();
    expect(view.find('input').exists()).toBe(false);
    expect(view.findAll('[data-test="summary-counts"] li')).toHaveLength(3);
  });

  it('updates live from sessions_changed and as the clock ticks (AC-3)', async () => {
    mockBackend();
    const view = await render();

    // The question is answered and a working session asks for permission.
    await events.sessionsChanged.emit({
      sessions: [
        summary('a-question', {
          ...folder(`${HOME}/work/alpha`),
          status: 'working',
          status_since: agoUs(0),
          running_tool: { tool_name: 'Bash', summary: 'cargo test', since: agoUs(0) },
          last_event_at: agoUs(0),
        }),
        summary('b-work', {
          ...folder(`${HOME}/work/beta`),
          status: 'needs_you',
          status_since: agoUs(0),
          attention: {
            request: { type: 'permission', tool_name: 'Bash', summary: 'rm -r dist' },
            since: agoUs(0),
            agent_id: null,
            mcp_server: null,
          },
          attentions: [
            {
              request: { type: 'permission', tool_name: 'Bash', summary: 'rm -r dist' },
              since: agoUs(0),
              agent_id: null,
              mcp_server: null,
            },
          ],
          last_event_at: agoUs(0),
        }),
      ],
    });
    await flushPromises();

    expect(line(view)).toBe('2 sessions need you · 3 working · 3 idle, across 4 projects');
    expect(card(view, 'needs-you').sub).toBe('longest 4m');
    expect(card(view, 'working').sub).toBe('2 sessions running tests · 1 session editing');

    vi.advanceTimersByTime(60_000);
    await flushPromises();
    expect(card(view, 'needs-you').sub).toBe('longest 5m');

    // Every wait is answered.
    await events.sessionsChanged.emit({
      sessions: (
        [
          ['a-perm', 'alpha'],
          ['b-work', 'beta'],
        ] as const
      ).map(([id, dir]) =>
        summary(id, {
          ...folder(`${HOME}/work/${dir}`),
          status: 'idle',
          status_since: agoUs(0),
          last_event_at: agoUs(0),
        }),
      ),
    });
    await flushPromises();
    expect(line(view)).toBe('Nothing needs you · 3 working · 5 idle, across 4 projects');
    expect(card(view, 'needs-you')).toEqual({
      label: 'Needs you',
      figure: '0',
      sub: 'Nothing waiting',
    });
    expect(view.find('[data-test="count-needs-you"]').classes()).not.toContain('count--alert');
  });

  it('counts an ended session in ended today, not as idle', async () => {
    mockBackend();
    const view = await render();
    await events.sessionsChanged.emit({
      sessions: [
        summary('a-idle', {
          ...folder(`${HOME}/work/alpha`),
          status: 'ended',
          status_since: agoUs(0),
          last_event_at: agoUs(0),
        }),
      ],
    });
    await flushPromises();
    expect(card(view, 'idle')).toEqual({ label: 'Idle', figure: '2', sub: '2 ended today' });
  });

  it('leaves out the sessions the ignore list hides: line, counts, ended today, projects', async () => {
    mockBackend();
    const view = await render();
    const hidden = ['a-question', 'g-idle', 'ended-now'].map((id) => ({
      source: 'claude-code' as const,
      id,
    }));
    await events.sessionsChanged.emit({ sessions: [], hidden });
    await flushPromises();

    expect(line(view)).toBe('1 session needs you · 3 working · 2 idle, across 3 projects');
    expect(card(view, 'needs-you')).toEqual({ label: 'Needs you', figure: '1', sub: 'longest 4m' });
    expect(card(view, 'idle')).toEqual({ label: 'Idle', figure: '2', sub: 'None ended today' });
    expect(shown(view).projects).toEqual(['alpha', 'beta', 'No project folder']);
  });

  it('starts "ended today" again at local midnight, live', async () => {
    // The next local midnight, as the app computes it.
    const midnightMs = dayStartUs(NOW_MS + 24 * 60 * 60 * 1000) / 1000;
    vi.setSystemTime(midnightMs - 30_000);
    listed = [
      summary('live', { status: 'idle', status_since: (midnightMs - 120_000) * 1000 }),
      summary('late', { status: 'ended', status_since: (midnightMs - 60_000) * 1000 }),
    ];
    mockBackend();
    const view = await render();
    expect(card(view, 'idle').sub).toBe('1 ended today');

    vi.advanceTimersByTime(60_000);
    await flushPromises();
    expect(card(view, 'idle').sub).toBe('None ended today');
  });

  it('shows no counts while the sessions cannot be read', async () => {
    mockIPC(
      (cmd) => {
        // oxlint-disable-next-line typescript/only-throw-error
        if (cmd === 'list_sessions') throw { kind: 'unavailable' };
        return undefined;
      },
      { shouldMockEvents: true },
    );
    const view = await render();
    expect(view.find('[data-test="summary-counts"]').exists()).toBe(false);
    expect(view.find('[data-test="home-line"]').exists()).toBe(false);
    expect(view.find('[role="alert"]').exists()).toBe(true);
  });

  it('has no accessibility violations in either theme, landmarks included', async () => {
    mockBackend();
    await render();
    vi.useRealTimers();
    expect(await axeViolations(document.body)).toEqual([]);
  });
});

/** What Home shows besides its title: the line, the counts, the Projects empty state. */
function shown(view: VueWrapper) {
  const empty = view.find('[data-test="projects-empty"]');
  return {
    line: view.find('[data-test="home-line"]').exists() ? line(view) : null,
    counts: view.find('[data-test="summary-counts"]').exists(),
    empty: empty.exists() ? empty.find('.projects-empty-title').text() : null,
    connect: view.find('[data-test="connect-claude-code"]').exists(),
    projects: view.findAll('[data-test="project-name"]').map((name) => name.text()),
  };
}

/** Every heading on the page: later sections must be absent, not empty boxes (AC-4). */
const headings = (view: VueWrapper) =>
  view.findAll('h1, h2, h3').map((heading) => `${heading.element.tagName} ${heading.text()}`);

describe('HomeScreen empty states (HOM-4)', () => {
  beforeEach(() => {
    listCalls = 0;
    connects = 0;
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    vi.useRealTimers();
  });

  it('nothing connected: points to Connect, with no counts', async () => {
    listed = [];
    mockBackend();
    const view = await render('none');
    expect(shown(view)).toEqual({
      line: null,
      counts: false,
      empty: 'Nothing connected',
      connect: true,
      projects: [],
    });
    await view.find('[data-test="connect-claude-code"]').trigger('click');
    expect(connects).toBe(1);
    expect(headings(view)).toEqual(['H1 Home', 'H2 Projects']);
  });

  it('no sessions yet: says where they come from, with no counts', async () => {
    listed = [];
    mockBackend();
    const view = await render('connected');
    expect(shown(view)).toEqual({
      line: null,
      counts: false,
      empty: 'No sessions yet',
      connect: false,
      projects: [],
    });
    expect(view.find('[data-test="projects-empty-note"]').exists()).toBe(false);
  });

  it('no sessions yet, connection unknown: does not promise sessions', async () => {
    listed = [];
    mockBackend();
    const view = await render('unknown');
    expect(shown(view).empty).toBe('No sessions yet');
    expect(view.find('[data-test="projects-empty-note"]').text()).toBe(
      'They appear once Claude Code is connected to Nakama.',
    );
  });

  it('nothing needs you: says so in the line and on a calm Needs you card', async () => {
    listed = fixture().filter((session) => session.status !== 'needs_you');
    mockBackend();
    const view = await render();
    expect(line(view)).toBe('Nothing needs you · 3 working · 3 idle, across 4 projects');
    expect(card(view, 'needs-you')).toEqual({
      label: 'Needs you',
      figure: '0',
      sub: 'Nothing waiting',
    });
    expect(view.find('[data-test="count-needs-you"]').classes()).not.toContain('count--alert');
  });

  it('no projects: every session has left Home, so the counts stay and Projects says why', async () => {
    listed = [summary('old', { status: 'ended', status_since: agoUs(2 * 3600) })];
    mockBackend();
    const view = await render();
    expect(shown(view)).toEqual({
      line: 'No live sessions',
      counts: true,
      empty: 'No recent sessions',
      connect: false,
      projects: [],
    });
  });

  it('shows sessions as usual when they exist but nothing is connected any more', async () => {
    listed = fixture();
    mockBackend();
    const view = await render('none');
    expect(shown(view).empty).toBeNull();
    expect(shown(view).projects).toEqual(['alpha', 'beta', 'gamma', 'No project folder']);
  });

  it('leaves the empty state as soon as a session starts (AC-3)', async () => {
    listed = [];
    mockBackend();
    const view = await render();
    await events.sessionsChanged.emit({
      sessions: [summary('first', { status: 'working', status_since: agoUs(0) })],
    });
    await flushPromises();
    expect(shown(view)).toMatchObject({
      line: 'Nothing needs you · 1 working, across 1 project',
      counts: true,
      empty: null,
      projects: ['alpha'],
    });
  });

  it('shows the empty state again when the ignore list hides every session', async () => {
    listed = [summary('only', { status: 'working', status_since: agoUs(0) })];
    mockBackend();
    const view = await render();
    expect(shown(view).counts).toBe(true);
    await events.sessionsChanged.emit({
      sessions: [],
      hidden: [{ source: 'claude-code', id: 'only' }],
    });
    await flushPromises();
    expect(shown(view)).toEqual({
      line: null,
      counts: false,
      empty: 'No sessions yet',
      connect: false,
      projects: [],
    });
  });

  it.each([
    ['nothing connected', 'none', []],
    ['no sessions yet', 'connected', []],
    ['connection unknown', 'unknown', []],
    ['no projects', 'connected', [summary('old', { status: 'ended', status_since: agoUs(7200) })]],
  ] as const)('has no accessibility violations in either theme: %s', async (_, state, sessions) => {
    listed = [...sessions];
    mockBackend();
    await render(state);
    vi.useRealTimers();
    expect(await axeViolations(document.body)).toEqual([]);
  });
});
