import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';

import { events, type SessionSummary } from '../../bindings';
import { resetTooltips } from '../../components/tooltip/controller';
import { axeViolations } from '../../test-utils/axe';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import HomeScreen from './HomeScreen.vue';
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

/** Home inside a `<main>`, as the shell renders it, so axe can check landmarks (`region`). */
const Page = defineComponent({ render: () => h('main', [h(HomeScreen)]) });

async function render(): Promise<VueWrapper> {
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
          },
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
