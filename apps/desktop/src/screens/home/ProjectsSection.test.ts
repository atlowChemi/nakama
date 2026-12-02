import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import {
  fakeTooltipTimers,
  hover,
  openTooltipText,
  setTruncated,
  unhover,
} from '@nakama/ui/test-utils/tooltip';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { SHOW_DELAY_MS } from '@nakama/ui/tooltip/useTooltip';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { type DOMWrapper, flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { events, type SessionSummary } from '../../bindings';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import { ATTENTION, type ConnectionState, NOT_REPORTING } from './projects';
import ProjectsSection from './ProjectsSection.vue';
import { HOLD_MAX_MS } from './useExpiryHold';

let listed: SessionSummary[] = [];

/** A Claude Code session key. */
const key = (id: string) => ({ source: 'claude-code' as const, id });
let listCalls = 0;
let wrapper: VueWrapper | null = null;

/** Mocks the backend: `list_sessions` returns `listed`, the home directory is {@link HOME}. */
function mockBackend(list: () => SessionSummary[] = () => listed): void {
  mockIPC(
    (cmd) => {
      if (cmd === 'list_sessions') {
        listCalls += 1;
        return list();
      }
      if (cmd === 'plugin:path|resolve_directory') return HOME;
      if (cmd === 'list_pinned_projects') return [];
      return undefined;
    },
    { shouldMockEvents: true },
  );
}

async function render(props: { connection?: ConnectionState } = {}): Promise<VueWrapper> {
  wrapper = mount(ProjectsSection, { attachTo: document.body, props });
  await flushPromises();
  return wrapper;
}

function rowTexts(view: VueWrapper): { title: string; meta: string; time: string }[] {
  return view.findAll('[data-test="session-row"]').map((row) => ({
    title: row.find('[data-test="session-title"]').text(),
    meta: row.find('[data-test="session-meta"]').text(),
    time: row.find('[data-test="session-time"] [aria-hidden="true"]').text(),
  }));
}

/** The project cards in DOM order, each with its name and the grid rows it spans. */
function gridCards(view: VueWrapper): { name: string; span: string }[] {
  const grid = view.find('[data-test="projects-grid"]').element;
  return Array.from(grid.children, (card) => ({
    name: card.querySelector('[data-test="project-name"]')?.textContent?.trim() ?? '',
    span: card instanceof HTMLElement ? card.style.getPropertyValue('grid-row-end') : '',
  }));
}

/** `sessions` as ended two days ago: their projects leave Home, and their cards go. */
const endedLongAgo = (sessions: readonly SessionSummary[]): SessionSummary[] =>
  sessions.map((session) => ({
    ...session,
    status: 'ended',
    status_since: agoUs(2 * 24 * 60 * 60),
  }));
const inFolder = (dir: string) =>
  fixture().filter((session) => (session.project_dir ?? session.start_cwd) === dir);
/** A session in a new project, `/srv/delta`. */
const delta = () => summary('new', { ...folder('/srv/delta'), title: 'Fix login bug' });

/** Ended `minutes` ago in `/srv/<dir>`. */
const endedAgo = (id: string, minutes: number, dir: string) =>
  summary(id, {
    ...folder(`/srv/${dir}`),
    status: 'ended',
    status_since: agoUs(minutes * 60),
    title: `Ended ${id}`,
  });
const rowTitles = (view: VueWrapper) =>
  view.findAll('[data-test="session-title"]').map((title) => title.text());
const tick = async (minutes: number) => {
  vi.advanceTimersByTime(minutes * 60_000);
  await flushPromises();
};

/** Advances the clock by `seconds`, moving the pointer over Projects every 10 seconds. */
const moveFor = async (view: VueWrapper, seconds: number) => {
  for (let elapsed = 0; elapsed < seconds; elapsed += 10) {
    vi.advanceTimersByTime(10_000);
    // oxlint-disable-next-line no-await-in-loop -- one step of the clock at a time
    await view.trigger('pointermove');
  }
  await flushPromises();
};

/** Opens the tooltip of `element`, cut off or not, and returns its text (or null). */
function tooltipOf(element: Element, truncated: boolean): string | null {
  setTruncated(element, truncated);
  hover(element);
  const text = openTooltipText();
  unhover(element);
  return text;
}

describe('ProjectsSection', () => {
  beforeEach(() => {
    listed = fixture();
    listCalls = 0;
    // Only the clock is fake: promises and Vue Test Utils' flushPromises keep real timers.
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    vi.useRealTimers();
  });

  it('renders each project with its name, path, summary and rows', async () => {
    mockBackend();
    const view = await render();

    const projects = view.findAll('[data-test="project"]').map((project) => ({
      name: project.find('[data-test="project-name"]').text(),
      path: project.find('[data-test="project-path"]').exists()
        ? project.find('[data-test="project-path"]').text()
        : null,
      summary: project.find('[data-test="project-summary"]').text(),
      rows: project.findAll('[data-test="session-title"]').map((title) => title.text()),
    }));
    expect(projects).toEqual([
      {
        name: 'alpha',
        path: '~/work/alpha',
        summary: '2 needs you · 2 working · 1 idle',
        rows: ['Stream review', 'Hook helper', 'Restore fixes', 'Schema tests', 'Vault backup PR'],
      },
      {
        name: 'beta',
        path: '~/work/beta',
        summary: '1 working · 1 ended',
        rows: ['Socket server', 'Fix the flaky test'],
      },
      { name: 'gamma', path: '/srv/gamma', summary: '1 idle', rows: ['Portfolio'] },
      { name: 'No project folder', path: null, summary: '1 idle', rows: ['Scratch'] },
    ]);

    expect(rowTexts(view).slice(0, 5)).toEqual([
      { title: 'Stream review', meta: 'asked a question', time: '12m' },
      { title: 'Hook helper', meta: 'permission for Bash', time: '4m' },
      { title: 'Restore fixes', meta: 'Bash · pnpm test', time: '2m' },
      { title: 'Schema tests', meta: 'Edit · src/state.rs', time: '15s' },
      { title: 'Vault backup PR', meta: 'finished turn', time: '25m' },
    ]);
    // Each row shows its status pill.
    expect(
      view.findAll('[data-test="session-row"]').map((row) => row.find('.pill').text()),
    ).toEqual([
      'Needs you',
      'Needs you',
      'Working',
      'Working',
      'Idle',
      'Working',
      'Ended',
      'Idle',
      'Idle',
    ]);
  });

  it('updates a row from sessions_changed, without listing again', async () => {
    mockBackend();
    const view = await render();
    expect(listCalls).toBe(1);

    await events.sessionsChanged.emit({
      sessions: [
        summary('g-idle', {
          ...folder('/srv/gamma'),
          status: 'working',
          status_since: agoUs(0),
          title: 'Portfolio',
          running_tool: { tool_name: 'Bash', summary: 'make build', since: agoUs(0) },
          last_event_at: agoUs(0),
          last_event_kind: 'tool.started',
        }),
      ],
    });
    await flushPromises();

    const gamma = view.findAll('[data-test="project"]').find((project) => {
      return project.find('[data-test="project-name"]').text() === 'gamma';
    });
    expect(gamma?.find('[data-test="project-summary"]').text()).toBe('1 working');
    expect(gamma?.find('.pill').text()).toBe('Working');
    expect(gamma?.find('[data-test="session-meta"]').text()).toBe('Bash · make build');
    expect(gamma?.find('[data-test="session-time"] [aria-hidden="true"]').text()).toBe('just now');
    expect(listCalls).toBe(1);
  });

  it('keeps a session in its card when it changes folder', async () => {
    mockBackend();
    const view = await render();
    const cards = () =>
      view.findAll('[data-test="project"]').map((project) => ({
        name: project.find('[data-test="project-name"]').text(),
        rows: project.findAll('[data-test="session-title"]').map((title) => title.text()),
      }));
    const before = cards();

    // b-work runs `cd apps/desktop`: Claude Code's cwd follows, its project folder does not.
    const beta = `${HOME}/work/beta`;
    await events.sessionsChanged.emit({
      sessions: [
        summary('b-work', {
          ...folder(beta),
          cwd: `${beta}/apps/desktop`,
          status: 'working',
          status_since: agoUs(30),
          title: 'Socket server',
          last_event_at: agoUs(0),
          last_event_kind: 'tool.finished',
        }),
      ],
    });
    await flushPromises();

    expect(cards()).toEqual(before);
    expect(cards().map((card) => card.name)).not.toContain('desktop');
  });

  it(
    "labels rows in a repository's worktrees, in the repository's card",
    async () => {
      const app = `${HOME}/repos/app`;
      listed = [
        summary('main', {
          ...folder(app),
          title: 'Main',
          project: { key: app, path: app, worktree: null },
        }),
        summary('wt', {
          ...folder(`${HOME}/repos/app-feature`),
          title: 'Feature',
          project: {
            key: app,
            path: app,
            worktree: { name: 'app-feature', branch: 'feature/login' },
          },
        }),
      ];
      mockBackend();
      const view = await render();

      const cards = view.findAll('[data-test="project"]');
      expect(cards.map((card) => card.find('[data-test="project-name"]').text())).toEqual(['app']);
      const rows = view.findAll('[data-test="session-row"]');
      const label = (title: string) =>
        rows
          .find((row) => row.find('[data-test="session-title"]').text() === title)
          ?.find('[data-test="session-worktree"]');
      expect(label('Main')?.exists()).toBe(false);
      expect(label('Feature')?.find('[aria-hidden="true"]').text()).toBe('feature/login');
      expect(label('Feature')?.find('.visually-hidden').text()).toBe(
        'Worktree app-feature, branch feature/login',
      );
      vi.useRealTimers();
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('adds a new session, and its project, as it arrives', async () => {
    listed = [];
    mockBackend();
    const view = await render();
    expect(view.find('[data-test="projects-empty"]').exists()).toBe(true);

    await events.sessionsChanged.emit({
      sessions: [
        summary('new', { ...folder(`${HOME}/code/delta`), status: 'working', title: 'Fresh' }),
      ],
    });
    await flushPromises();

    expect(view.find('[data-test="projects-empty"]').exists()).toBe(false);
    expect(view.find('[data-test="project-name"]').text()).toBe('delta');
    expect(view.find('[data-test="session-title"]').text()).toBe('Fresh');
  });

  it('ticks the time in status', async () => {
    mockBackend();
    const view = await render();
    expect(rowTexts(view)[1]?.time).toBe('4m');

    vi.advanceTimersByTime(60_000);
    await flushPromises();

    expect(rowTexts(view)[1]?.time).toBe('5m');
  });

  it('shows the empty state when there are no sessions yet', async () => {
    listed = [];
    mockBackend();
    const view = await render();

    const empty = view.find('[data-test="projects-empty"]');
    expect(empty.findAll('p').map((line) => line.text())).toEqual([
      'No sessions yet',
      'Claude Code sessions, from the terminal or Claude Desktop, show up here under their project as soon as they start.',
      'They appear once Claude Code is connected to Nakama.',
    ]);
    expect(empty.text()).not.toMatch(/\bin a terminal\b/);
    expect(view.find('[data-test="project"]').exists()).toBe(false);
  });

  it('says nothing is connected when told so, without promising sessions', async () => {
    listed = [];
    mockBackend();
    const view = await render({ connection: 'none' });

    const empty = view.find('[data-test="projects-empty"]');
    expect(empty.find('.empty-state-title').text()).toBe('Nothing connected');
    expect(empty.find('[data-test="empty-state-note"]').exists()).toBe(false);
  });

  it('asks for a review when the connection needs attention, above the projects too', async () => {
    listed = [summary('a')];
    mockBackend();
    const view = await render({ connection: 'attention' });

    const attention = view.find('[data-test="attention"]');
    expect(attention.text()).toContain(ATTENTION.title);
    expect(view.find('[data-test="projects-grid"]').exists()).toBe(true);
    await attention.find('button').trigger('click');
    expect(view.emitted('connect')).toHaveLength(1);

    await view.setProps({ connection: 'connected' });
    expect(view.find('[data-test="attention"]').exists()).toBe(false);
  });

  it(
    'says a connected Claude Code is not reporting, with the /doctor hint (Q40)',
    async () => {
      listed = [summary('a')];
      mockBackend();
      const view = await render({ connection: 'quiet' });

      const block = view.find('[data-test="not-reporting"]');
      expect(block.text()).toContain(NOT_REPORTING.title);
      expect(block.text()).toContain('/doctor');
      // Nothing in Nakama fixes it, so there is no button.
      expect(block.find('button').exists()).toBe(false);
      expect(view.find('[data-test="attention"]').exists()).toBe(false);
      expect(view.find('[data-test="projects-grid"]').exists()).toBe(true);
      expect(await axeViolations(rootElement(view))).toEqual([]);

      await view.setProps({ connection: 'connected' });
      expect(view.find('[data-test="not-reporting"]').exists()).toBe(false);
    },
    AXE_TIMEOUT_MS,
  );

  it('drops the connection note once Claude Code is known to be connected', async () => {
    listed = [];
    mockBackend();
    const view = await render({ connection: 'connected' });

    expect(view.find('.empty-state-title').text()).toBe('No sessions yet');
    expect(view.find('[data-test="empty-state-note"]').exists()).toBe(false);
  });

  it('counts the Ended rows a card leaves out', async () => {
    listed = [
      summary('live', { status: 'working' }),
      ...Array.from({ length: 5 }, (_, index) =>
        summary(`e${index}`, { status: 'ended', status_since: agoUs(600 + index) }),
      ),
    ];
    mockBackend();
    const view = await render();

    expect(view.findAll('[data-test="session-row"]')).toHaveLength(4);
    expect(view.find('[data-test="project-more"]').text()).toBe('2 more ended');
    expect(view.find('[data-test="project-summary"]').text()).toBe('1 working · 5 ended');
  });

  it('says so when every session ended over a day ago', async () => {
    listed = [summary('old', { status: 'ended', status_since: agoUs(2 * 24 * 3600) })];
    mockBackend();
    const view = await render();

    expect(view.find('[data-test="project"]').exists()).toBe(false);
    expect(view.find('[data-test="projects-empty"]').text()).toContain('No recent sessions');
  });

  it('shows neither rows nor the empty state while loading', () => {
    mockBackend();
    wrapper = mount(ProjectsSection, { attachTo: document.body });

    expect(wrapper.attributes('aria-busy')).toBe('true');
    expect(wrapper.find('[data-test="projects-empty"]').exists()).toBe(false);
  });

  it('says why when the sessions cannot be read', async () => {
    mockIPC(
      (cmd) => {
        // Tauri rejects a failed command with its error value, which is not an Error.
        // oxlint-disable-next-line typescript/only-throw-error
        if (cmd === 'list_sessions') throw { kind: 'storage', message: 'disk I/O error' };
        return undefined;
      },
      { shouldMockEvents: true },
    );
    const view = await render();

    expect(view.find('[role="alert"]').text()).toBe('Sessions could not be read: disk I/O error');
    expect(view.find('[data-test="projects-empty"]').exists()).toBe(false);
  });

  it('renders agent text as text, never as HTML', async () => {
    listed = [
      summary('x', {
        ...folder('/tmp/<img src=x onerror=alert(1)>'),
        title: '<b>bold</b>',
        running_tool: { tool_name: '<script>', summary: '<i>hi</i>', since: 1 },
        status: 'working',
      }),
    ];
    mockBackend();
    const view = await render();

    expect(view.find('[data-test="session-title"]').text()).toBe('<b>bold</b>');
    expect(view.find('[data-test="session-meta"]').text()).toBe('<script> · <i>hi</i>');
    expect(view.find('[data-test="project-name"]').text()).toBe('<img src=x onerror=alert(1)>');
    expect(view.find('b').exists()).toBe(false);
    expect(view.find('img').exists()).toBe(false);
    expect(view.find('i').exists()).toBe(false);
  });

  it('moves keyboard focus through the rows in the order they are shown', async () => {
    mockBackend();
    const view = await render();
    const root = rootElement(view);

    // Tab stops only: the heading takes focus from code (tabindex -1), never from Tab.
    const focusable = [
      ...root.querySelectorAll<HTMLElement>('a[href], button, input, select, textarea, [tabindex]'),
    ].filter((element) => element.tabIndex >= 0);
    // Nothing reorders Tab with a positive tabindex. Each card's pin button (HOM-6) comes before
    // its rows, and the rows are the only other stops; the no-directory group has no pin.
    expect(focusable.every((element) => element.tabIndex <= 0)).toBe(true);
    const row = 'session-row';
    const pin = 'pin-button';
    expect(focusable.map((element) => element.dataset.test)).toEqual([
      pin,
      row,
      row,
      row,
      row,
      row,
      pin,
      row,
      row,
      pin,
      row,
      row,
    ]);
    const rows = focusable.filter((element) => element.dataset.test === row);
    expect(
      rows.map((element) => element.querySelector('[data-test="session-title"]')?.textContent),
    ).toEqual([
      'Stream review',
      'Hook helper',
      'Restore fixes',
      'Schema tests',
      'Vault backup PR',
      'Socket server',
      'Fix the flaky test',
      'Portfolio',
      'Scratch',
    ]);
    for (const element of focusable) {
      element.focus();
      expect(document.activeElement).toBe(element);
    }
  });

  describe('sessions started from another one', () => {
    const alpha = `${HOME}/work/alpha`;

    function linked(): SessionSummary[] {
      return [
        summary('lead', { ...folder(alpha), title: 'Fix login bug', status_since: agoUs(100) }),
        summary('docs', {
          ...folder(alpha),
          title: 'Write the docs',
          parent: key('lead'),
          status: 'working',
          status_since: agoUs(50),
        }),
        summary('elsewhere', {
          ...folder(`${HOME}/work/beta`),
          title: null,
          last_prompt_preview: 'Bump the version',
          parent: key('lead'),
        }),
        summary('plain', { ...folder(alpha), title: null, last_prompt_preview: null }),
      ];
    }

    it('nests a child under its parent, labelled for screen readers', async () => {
      listed = linked();
      mockBackend();
      const view = await render();
      const [alphaCard] = view.findAll('[data-test="project"]');
      const nested = alphaCard?.find('[data-test="session-children"]');
      expect(nested?.attributes('aria-label')).toBe('Sessions started from Fix login bug');
      const child = nested?.find('[data-test="session-row"]');
      expect(child?.find('[data-test="session-title"]').text()).toBe('Write the docs');
      expect(child?.find('[data-test="session-parent"]').text()).toBe(
        'Started from Fix login bug.',
      );
      expect(child?.find('[data-test="session-parent"]').classes()).toContain('visually-hidden');
      // The child's list sits inside its parent's list item.
      expect(
        nested?.element.parentElement?.querySelector('[data-test="session-title"]')?.textContent,
      ).toBe('Fix login bug');
      expect(alphaCard?.findAll('[data-test="session-started-from"]')).toHaveLength(0);
    });

    it('names the parent on a child in another card, and falls back to the prompt', async () => {
      listed = linked();
      mockBackend();
      const view = await render();
      const betaCard = view.findAll('[data-test="project"]')[1];
      expect(betaCard?.find('[data-test="session-title"]').text()).toBe('Bump the version');
      expect(betaCard?.find('[data-test="session-started-from"]').text()).toBe(
        'Started from Fix login bug',
      );
      expect(betaCard?.find('[data-test="session-children"]').exists()).toBe(false);
      const titles = view.findAll('[data-test="session-title"]').map((title) => title.text());
      expect(titles).toContain('Untitled session');
    });

    it(
      'says how many ended sessions a row leaves out',
      async () => {
        listed = [
          ...linked(),
          ...Array.from({ length: 5 }, (_, index) =>
            summary(`ended-${index}`, {
              ...folder(alpha),
              status: 'ended',
              status_since: agoUs(1000 + index),
              parent: key('lead'),
            }),
          ),
        ];
        mockBackend();
        const view = await render();
        const [alphaCard] = view.findAll('[data-test="project"]');
        expect(alphaCard?.find('[data-test="session-more"]').text()).toBe('2 more ended');
        expect(alphaCard?.find('[data-test="session-children"]').findAll('li')).toHaveLength(4);
        vi.useRealTimers();
        expect(await axeViolations(rootElement(view))).toEqual([]);
      },
      AXE_TIMEOUT_MS,
    );

    it(
      'has no accessibility violations in either theme',
      async () => {
        listed = linked();
        mockBackend();
        const view = await render();
        vi.useRealTimers();

        expect(await axeViolations(rootElement(view))).toEqual([]);
      },
      AXE_TIMEOUT_MS,
    );
  });

  describe('masonry layout', () => {
    /** A ResizeObserver that reports the heights a test gives it. */
    class FakeResizeObserver {
      static latest: FakeResizeObserver | null = null;
      readonly observed = new Set<Element>();
      disconnected = false;

      constructor(private readonly callback: ResizeObserverCallback) {
        FakeResizeObserver.latest = this;
      }

      observe(target: Element): void {
        this.observed.add(target);
      }

      unobserve(target: Element): void {
        this.observed.delete(target);
      }

      disconnect(): void {
        this.observed.clear();
        this.disconnected = true;
      }

      /** Reports every observed element at the height `heightOf` gives it. */
      report(heightOf: (target: Element) => number): void {
        const entries = [...this.observed].map((target) => {
          const blockSize = heightOf(target);
          const size = { blockSize, inlineSize: 400 };
          return {
            target,
            borderBoxSize: [size],
            contentBoxSize: [size],
            devicePixelContentBoxSize: [size],
            contentRect: new DOMRect(0, 0, 400, blockSize),
          };
        });
        this.callback(entries, this);
      }
    }

    /** Animation frames run only when a test asks, so it sees the layout before and after. */
    let frames = new Map<number, FrameRequestCallback>();
    let nextFrame = 0;
    function runFrames(): void {
      const due = [...frames.values()];
      frames = new Map();
      for (const callback of due) callback(0);
    }

    function observer(): FakeResizeObserver {
      const latest = FakeResizeObserver.latest;
      if (!latest) throw new Error('no ResizeObserver was created');
      return latest;
    }

    /** Each card's height, by project name: what the observer reports and what layout measures. */
    let heights: Record<string, number> = {};
    const heightOf = (card: Element): number =>
      heights[card.querySelector('[data-test="project-name"]')?.textContent?.trim() ?? ''] ?? 0;

    beforeEach(() => {
      FakeResizeObserver.latest = null;
      frames = new Map();
      heights = { alpha: 300, beta: 120, gamma: 60, 'No project folder': 90 };
      vi.stubGlobal('ResizeObserver', FakeResizeObserver);
      vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
        nextFrame += 1;
        frames.set(nextFrame, callback);
        return nextFrame;
      });
      vi.stubGlobal('cancelAnimationFrame', (id: number) => frames.delete(id));
      // Cards the observer has not reported on yet are measured.
      vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
        this: HTMLElement,
      ) {
        return new DOMRect(0, 0, 400, heightOf(this));
      });
    });

    afterEach(() => {
      vi.unstubAllGlobals();
      vi.restoreAllMocks();
    });

    /** The spans of alpha, beta, gamma and No project folder at their usual heights. */
    const USUAL_SPANS = ['span 312', 'span 132', 'span 72', 'span 102'];

    it('spans each card over its height and the gap below it, in 1 px rows', async () => {
      mockBackend();
      const view = await render();
      const grid = view.find('[data-test="projects-grid"]');

      // Before the first layout the grid is an ordinary one, so cards cannot overlap.
      expect(grid.classes()).not.toContain('is-masonry');
      expect(gridCards(view).map((card) => card.span)).toEqual(['', '', '', '']);

      // The first layout runs in the frame before the first paint.
      expect(frames.size).toBe(1);
      runFrames();
      await flushPromises();
      expect(grid.classes()).toContain('is-masonry');
      // 1 px rows and a 12 px gap: ceil(height + 12).
      expect(gridCards(view)).toEqual([
        { name: 'alpha', span: 'span 312' },
        { name: 'beta', span: 'span 132' },
        { name: 'gamma', span: 'span 72' },
        { name: 'No project folder', span: 'span 102' },
      ]);
    });

    it('lays out at once when the observer reports, without waiting for a frame', async () => {
      mockBackend();
      const view = await render();
      runFrames();

      // A row wraps or is added: the card grows. Its new span is written before the next paint.
      heights.gamma = 200.5;
      observer().report(heightOf);
      expect(gridCards(view).find((card) => card.name === 'gamma')?.span).toBe('span 213');
      expect(frames.size).toBe(0);

      // A report also takes over a frame already requested.
      await events.sessionsChanged.emit({ sessions: [delta()] });
      await flushPromises();
      expect(frames.size).toBe(1);
      observer().report(heightOf);
      expect(frames.size).toBe(0);
    });

    it('observes cards as they come, and stops observing them as they go', async () => {
      mockBackend();
      const view = await render();
      runFrames();
      expect(observer().observed.size).toBe(4);

      heights.delta = 44;
      await events.sessionsChanged.emit({ sessions: [delta()] });
      await flushPromises();
      runFrames();
      expect(gridCards(view).find((card) => card.name === 'delta')?.span).toBe('span 56');
      expect(observer().observed.size).toBe(5);

      const gamma = view
        .findAll('[data-test="project"]')
        .find((card) => card.find('[data-test="project-name"]').text() === 'gamma')?.element;
      await events.sessionsChanged.emit({ sessions: endedLongAgo(inFolder('/srv/gamma')) });
      await flushPromises();
      expect(gridCards(view).map((card) => card.name)).not.toContain('gamma');
      expect(gamma && observer().observed.has(gamma)).toBe(false);
      expect(observer().observed.size).toBe(4);
    });

    it('starts over as an ordinary grid when the cards come back', async () => {
      mockBackend();
      const view = await render();
      runFrames();
      await flushPromises();
      expect(view.find('[data-test="projects-grid"]').classes()).toContain('is-masonry');

      await events.sessionsChanged.emit({ sessions: endedLongAgo(fixture()) });
      await flushPromises();
      expect(view.find('[data-test="projects-grid"]').exists()).toBe(false);

      await events.sessionsChanged.emit({ sessions: fixture() });
      await flushPromises();
      // A new grid: unmeasured, so not masonry until its first layout.
      expect(view.find('[data-test="projects-grid"]').classes()).not.toContain('is-masonry');
      runFrames();
      await flushPromises();
      expect(view.find('[data-test="projects-grid"]').classes()).toContain('is-masonry');
      expect(gridCards(view).map((card) => card.span)).toEqual(USUAL_SPANS);
    });

    it('stops observing when the section unmounts', async () => {
      mockBackend();
      const view = await render();
      runFrames();
      await events.sessionsChanged.emit({ sessions: [delta()] });
      await flushPromises();
      expect(frames.size).toBe(1);

      const resizes = observer();
      view.unmount();
      wrapper = null;
      expect(resizes.disconnected).toBe(true);
      // The frame it had requested is cancelled.
      expect(frames.size).toBe(0);
    });

    it('keeps the cards in alphabetical DOM order, so Tab and screen readers follow it', async () => {
      // Uneven heights: a masonry library that moved cards to the shortest column would reorder.
      heights = { alpha: 40, beta: 400, gamma: 40, 'No project folder': 40 };
      mockBackend();
      const view = await render();
      const grid = view.find('[data-test="projects-grid"]').element;
      const before = [...grid.children];

      runFrames();
      observer().report(heightOf);

      // The same elements, in the same order: nothing was moved.
      const after = [...grid.children];
      expect(after).toHaveLength(before.length);
      for (const [index, card] of after.entries()) expect(card).toBe(before[index]);
      expect(gridCards(view).map((card) => card.name)).toEqual([
        'alpha',
        'beta',
        'gamma',
        'No project folder',
      ]);
      // A span is the only thing set on a card: none is placed on a row or column, or reordered.
      for (const card of after) {
        if (!(card instanceof HTMLElement)) throw new TypeError('a card is not an element');
        const set = Array.from({ length: card.style.length }, (_, i) => card.style.item(i));
        expect(set).toEqual(['grid-row-end']);
        expect(card.style.getPropertyValue('grid-row-end')).toMatch(/^span \d+$/);
      }
      // So keyboard focus still moves through the cards alphabetically.
      const projectOfRow = [...rootElement(view).querySelectorAll('[data-test="session-row"]')].map(
        (row) => row.closest('[data-test="project"]')?.querySelector('h3')?.textContent?.trim(),
      );
      expect([...new Set(projectOfRow)]).toEqual(['alpha', 'beta', 'gamma', 'No project folder']);
    });
  });

  describe('text cut off with an ellipsis', () => {
    const longPath = `${HOME}/work/${'a-very-long-folder-name-'.repeat(4)}app`;
    const longTitle = `Fix login bug ${'and the session timeout '.repeat(6)}`.trim();
    const longCommand = `pnpm test ${'--filter app '.repeat(10)}`.trim();
    const parentTitle = `Plan the release ${'and its notes '.repeat(6)}`.trim();

    function long(): SessionSummary[] {
      return [
        summary('lead', { ...folder('/srv/other'), title: parentTitle }),
        summary('long', {
          ...folder(longPath),
          title: longTitle,
          parent: key('lead'),
          status: 'working',
          running_tool: { tool_name: 'Bash', summary: longCommand, since: agoUs(5) },
        }),
      ];
    }

    /** The long session's row. */
    async function longRow(): Promise<VueWrapper> {
      listed = long();
      mockBackend();
      const view = await render();
      return view;
    }

    function rowOf(view: VueWrapper) {
      const row = view
        .findAll('[data-test="session-row"]')
        .find((link) => link.find('[data-test="session-title"]').text() === longTitle);
      if (!row) throw new Error('no row for the long session');
      return row;
    }

    it('shows the full text in a tooltip when it is cut off', async () => {
      const view = await longRow();
      fakeTooltipTimers(NOW_MS);
      const row = rowOf(view);
      const part = (test: string) => row.find(`[data-test="${test}"]`).element;

      expect(tooltipOf(part('session-title'), true)).toBe(longTitle);
      expect(tooltipOf(part('session-meta-line'), true)).toBe(`Bash · ${longCommand}`);
      expect(tooltipOf(part('session-started-from'), true)).toBe(`Started from ${parentTitle}`);
      expect(row.find('[data-test="session-started-from"]').text()).toBe(
        `Started from ${parentTitle}`,
      );

      // The path has one too; the name wraps rather than cuts off, so it has none.
      const card = view
        .findAll('[data-test="project"]')
        .find((project) => project.find('[data-test="session-title"]').text() === longTitle);
      const path = card?.find('[data-test="project-path"]').element;
      if (!path) throw new Error('no path on the long card');
      expect(tooltipOf(path, true)).toBe(`~/work/${'a-very-long-folder-name-'.repeat(4)}app`);
      const name = card?.find('[data-test="project-name"]').element;
      if (!name) throw new Error('no name on the long card');
      name.dispatchEvent(new Event('pointerenter'));
      vi.advanceTimersByTime(1_000);
      expect(openTooltipText()).toBeNull();
    });

    it('sets no native title, and shows no tooltip on text shown in full', async () => {
      const view = await longRow();
      fakeTooltipTimers(NOW_MS);
      const row = rowOf(view);
      const parts = ['session-title', 'session-meta-line', 'session-started-from'].map(
        (test) => row.find(`[data-test="${test}"]`).element,
      );
      for (const part of parts) {
        expect(tooltipOf(part, false)).toBeNull();
        // Cut off, then wide enough again (a window resize): the tooltip follows.
        expect(tooltipOf(part, true)).not.toBeNull();
        expect(tooltipOf(part, false)).toBeNull();
      }
      expect(view.findAll('[title]')).toEqual([]);
    });

    it('shows the cut-off title when its row gets keyboard focus', async () => {
      const view = await longRow();
      fakeTooltipTimers(NOW_MS);
      const row = rowOf(view);
      setTruncated(row.find('[data-test="session-title"]').element, true);

      row.element.dispatchEvent(new FocusEvent('focusin'));
      vi.advanceTimersByTime(SHOW_DELAY_MS);
      expect(openTooltipText()).toBe(longTitle);
      row.element.dispatchEvent(new FocusEvent('focusout'));
      vi.advanceTimersByTime(1_000);
      expect(openTooltipText()).toBeNull();
    });

    it('updates an open tooltip when the text changes', async () => {
      const view = await longRow();
      fakeTooltipTimers(NOW_MS);
      const title = rowOf(view).find('[data-test="session-title"]').element;
      setTruncated(title, true);
      hover(title);

      const renamed = `${longTitle} again`;
      const sessions = long();
      for (const session of sessions) if (session.key.id === 'long') session.title = renamed;
      await events.sessionsChanged.emit({ sessions });
      await flushPromises();
      expect(openTooltipText()).toBe(renamed);
    });

    it(
      'names the row once: the tooltips add nothing to its accessible name',
      async () => {
        const view = await longRow();
        const row = rowOf(view);
        fakeTooltipTimers(NOW_MS);
        const title = row.find('[data-test="session-title"]').element;
        setTruncated(title, true);
        hover(title);
        expect(openTooltipText()).toBe(longTitle);

        axe.setup(document.body);
        let name: string;
        try {
          name = axe.commons.text.accessibleText(row.element);
        } finally {
          axe.teardown();
        }
        const count = (text: string) => name.split(text).length - 1;
        expect(count(longTitle)).toBe(1);
        expect(count(longCommand)).toBe(1);
        expect(count(`Started from ${parentTitle}`)).toBe(1);
        vi.useRealTimers();

        expect(await axeViolations(rootElement(view))).toEqual([]);
      },
      AXE_TIMEOUT_MS,
    );
  });

  describe('ended sessions leaving Home after an hour (HOM-7)', () => {
    beforeEach(() => {
      listed = [
        summary('live', { ...folder('/srv/kept'), title: 'Live one' }),
        endedAgo('kept', 58.5, 'kept'),
        endedAgo('alone', 59.5, 'gone'),
        endedAgo('expired', 61, 'kept'),
      ];
    });

    it('shows sessions that ended within the hour and drops them live as it passes', async () => {
      mockBackend();
      const view = await render();
      expect(rowTitles(view)).toEqual(['Ended alone', 'Live one', 'Ended kept']);

      // An hour after it ended, `alone` leaves, and its project with it.
      await tick(0.5);
      expect(rowTitles(view)).toEqual(['Live one', 'Ended kept']);
      expect(view.findAll('[data-test="project-name"]').map((name) => name.text())).toEqual([
        'kept',
      ]);
      expect(view.find('[data-test="project-summary"]').text()).toBe('1 idle · 1 ended');

      // The live session keeps its card once the last ended row has left.
      await tick(1);
      expect(rowTitles(view)).toEqual(['Live one']);
      expect(view.find('[data-test="project-summary"]').text()).toBe('1 idle');
      expect(listCalls).toBe(1);
    });

    it('holds rows in place while the pointer is over Projects, then drops them', async () => {
      mockBackend();
      const view = await render();
      await view.trigger('pointerenter');

      // `alone` left Home 10 seconds ago.
      await tick(40 / 60);
      expect(rowTitles(view)).toEqual(['Ended alone', 'Live one', 'Ended kept']);
      // Other changes still show at once.
      await events.sessionsChanged.emit({ sessions: [delta()] });
      await flushPromises();
      expect(rowTitles(view)).toContain('Fix login bug');

      await view.trigger('pointerleave');
      await flushPromises();
      expect(rowTitles(view)).toEqual(['Fix login bug', 'Live one', 'Ended kept']);
    });

    it(`lets go of a pointer that has not moved for ${HOLD_MAX_MS / 1000} seconds`, async () => {
      mockBackend();
      const view = await render();
      await view.trigger('pointerenter');
      await tick(HOLD_MAX_MS / 60_000);
      expect(rowTitles(view)).toContain('Ended alone');
      await tick(1 / 60);
      expect(rowTitles(view)).not.toContain('Ended alone');
    });

    it(`never holds a session more than ${HOLD_MAX_MS / 1000} seconds past its hour`, async () => {
      mockBackend();
      const view = await render();
      await view.trigger('pointerenter');

      // `alone` left at 30 s: a moving pointer keeps it until 30 s + the cap, and no longer.
      await moveFor(view, 70);
      expect(rowTitles(view)).toContain('Ended alone');
      await moveFor(view, 10);
      expect(rowTitles(view)).not.toContain('Ended alone');

      // Three hours on, nothing that ended over an hour and the cap ago is left.
      await moveFor(view, 3 * 60 * 60);
      expect(rowTitles(view)).toEqual(['Live one']);
    });

    it('lets go when the window loses focus or is hidden', async () => {
      mockBackend();
      const view = await render();
      await view.trigger('pointerenter');
      await tick(40 / 60);
      expect(rowTitles(view)).toContain('Ended alone');

      const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await flushPromises();
      expect(rowTitles(view)).not.toContain('Ended alone');
      hasFocus.mockRestore();

      // Back in front, the pointer holds again, until the window is hidden.
      await view.trigger('pointermove');
      // `kept` left at 90 s; the moving pointer holds it until 90 s + the cap.
      await moveFor(view, 70);
      expect(rowTitles(view)).toContain('Ended kept');
      const hidden = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
      document.dispatchEvent(new Event('visibilitychange'));
      await flushPromises();
      expect(rowTitles(view)).not.toContain('Ended kept');
      hidden.mockRestore();
    });

    it('holds rows in place while focus is in Projects', async () => {
      mockBackend();
      const view = await render();
      const rows = view.findAll('[data-test="session-row"]');
      const [first, second] = [rows[0]?.element, rows[1]?.element];
      if (!(first instanceof HTMLElement && second instanceof HTMLElement)) throw new Error('rows');
      first.focus();
      await view.trigger('focusin');
      await tick(40 / 60);
      expect(rowTitles(view)).toContain('Ended alone');

      // Moving between rows keeps the hold.
      await rows[0]?.trigger('focusout', { relatedTarget: second });
      second.focus();
      await rows[1]?.trigger('focusin');
      await flushPromises();
      expect(rowTitles(view)).toContain('Ended alone');

      // Focus leaving Projects lets them go.
      second.blur();
      await rows[1]?.trigger('focusout', { relatedTarget: document.body });
      await flushPromises();
      expect(rowTitles(view)).toEqual(['Live one', 'Ended kept']);
    });

    it('lets go when the focused element is removed, which fires no focusout', async () => {
      mockBackend();
      const view = await render({ connection: 'attention' });
      const button = view.find('[data-test="attention"] button').element;
      if (!(button instanceof HTMLElement)) throw new Error('no button');
      button.focus();
      await view.trigger('focusin');
      await tick(20 / 60);
      expect(rowTitles(view)).toContain('Ended alone');

      // The connection is repaired elsewhere: the box and its focused button go.
      await view.setProps({ connection: 'connected' });
      await tick(15 / 60);
      expect(rowTitles(view)).not.toContain('Ended alone');
    });

    it('never shows a session that had left before the pointer came in', async () => {
      mockBackend(() => []);
      const view = await render();
      await view.trigger('pointerenter');
      await events.sessionsChanged.emit({ sessions: listed });
      await flushPromises();
      expect(rowTitles(view)).not.toContain('Ended expired');
    });
  });
});

/** The project cards' names, in order. */
const names = (view: VueWrapper) =>
  view.findAll('[data-test="project-name"]').map((name) => name.text());
const pinButtonOf = (view: VueWrapper, name: string) => {
  const card = view
    .findAll('[data-test="project"]')
    .find((found) => found.find('[data-test="project-name"]').text() === name);
  if (!card) throw new Error(`no card ${name}`);
  return card.find<HTMLButtonElement>('[data-test="pin-button"]');
};
/** A button's accessible name: the text of what aria-labelledby points to. */
const nameOf = (button: DOMWrapper<HTMLButtonElement>) => {
  const id = button.attributes('aria-labelledby');
  return id ? (document.getElementById(id)?.textContent ?? '') : '';
};

describe('ProjectsSection pinned projects (HOM-6)', () => {
  let pins: string[] = [];
  let calls: string[] = [];

  const result = () => pins.map((pin) => ({ project: pin, pinned_at: 0 }));

  function mockPins(): void {
    mockIPC(
      (cmd, args) => {
        if (cmd === 'list_sessions') return listed;
        if (cmd === 'plugin:path|resolve_directory') return HOME;
        const project =
          typeof args === 'object' && args !== null && 'project' in args
            ? String(args.project)
            : '';
        if (cmd === 'list_pinned_projects') return result();
        if (cmd === 'pin_project') {
          calls.push(`pin ${project}`);
          if (!pins.includes(project)) pins.push(project);
          return result();
        }
        if (cmd === 'unpin_project') {
          calls.push(`unpin ${project}`);
          pins = pins.filter((pin) => pin !== project);
          return result();
        }
        return undefined;
      },
      { shouldMockEvents: true },
    );
  }

  beforeEach(() => {
    listed = fixture();
    pins = [];
    calls = [];
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    vi.useRealTimers();
  });

  it('starts with the stored pins first', async () => {
    pins = [`${HOME}/work/beta`];
    mockPins();
    const view = await render();
    expect(names(view)).toEqual(['beta', 'alpha', 'gamma', 'No project folder']);
  });

  it('pins and unpins a card from its labelled button, moving it and back', async () => {
    mockPins();
    const view = await render();
    expect(names(view)).toEqual(['alpha', 'beta', 'gamma', 'No project folder']);
    const gamma = pinButtonOf(view, 'gamma');
    expect(gamma.element.tagName).toBe('BUTTON');
    expect(gamma.attributes('type')).toBe('button');
    expect(nameOf(gamma)).toBe('Pin gamma');
    // The no-directory group is not a folder: no pin.
    expect(pinButtonOf(view, 'No project folder').exists()).toBe(false);

    await gamma.trigger('click');
    await flushPromises();
    expect(calls).toEqual(['pin /srv/gamma']);
    expect(names(view)).toEqual(['gamma', 'alpha', 'beta', 'No project folder']);
    expect(nameOf(pinButtonOf(view, 'gamma'))).toBe('Unpin gamma');

    await pinButtonOf(view, 'beta').trigger('click');
    await flushPromises();
    expect(names(view)).toEqual(['gamma', 'beta', 'alpha', 'No project folder']);

    await pinButtonOf(view, 'gamma').trigger('click');
    await flushPromises();
    expect(calls).toEqual(['pin /srv/gamma', `pin ${HOME}/work/beta`, 'unpin /srv/gamma']);
    expect(names(view)).toEqual(['beta', 'alpha', 'gamma', 'No project folder']);
  });

  it('keeps keyboard focus on the pin button as its card moves', async () => {
    mockPins();
    const view = await render();
    const button = pinButtonOf(view, 'gamma');
    button.element.focus();
    expect(document.activeElement).toBe(button.element);
    await button.trigger('click');
    await flushPromises();
    expect(names(view)[0]).toBe('gamma');
    expect(document.activeElement).toBe(pinButtonOf(view, 'gamma').element);
  });

  it('moves focus on when unpinning removes the focused card', async () => {
    pins = [`${HOME}/work/quiet`];
    mockPins();
    const view = await render();
    expect(names(view)).toEqual(['quiet', 'alpha', 'beta', 'gamma', 'No project folder']);
    const quiet = pinButtonOf(view, 'quiet');
    quiet.element.focus();
    await quiet.trigger('click');
    await flushPromises();
    // Gone (no session on Home): the pin of the card now in its place has focus.
    expect(names(view)).toEqual(['alpha', 'beta', 'gamma', 'No project folder']);
    expect(document.activeElement).toBe(pinButtonOf(view, 'alpha').element);
  });

  it('moves focus to the Projects heading when the last card goes', async () => {
    listed = [];
    pins = [`${HOME}/work/quiet`];
    mockPins();
    const view = await render();
    const quiet = pinButtonOf(view, 'quiet');
    quiet.element.focus();
    await quiet.trigger('click');
    await flushPromises();
    expect(names(view)).toEqual([]);
    expect(document.activeElement).toBe(view.find('#projects-heading').element);
  });

  it('keeps a pinned card when its sessions have all left Home', async () => {
    pins = [`${HOME}/work/beta`];
    listed = fixture().filter((session) => session.key.id !== 'b-work');
    mockPins();
    const view = await render();
    expect(names(view)[0]).toBe('beta');
    // Its ended session leaves an hour after it ended (30 minutes ago in the fixture).
    vi.advanceTimersByTime(31 * 60_000);
    await flushPromises();
    const card = view.findAll('[data-test="project"]')[0]!;
    expect(card.find('[data-test="project-name"]').text()).toBe('beta');
    expect(card.findAll('[data-test="session-row"]')).toHaveLength(0);
    expect(card.find('[data-test="project-none"]').text()).toBe('No recent sessions');
  });

  it('says so when the pins cannot be read, and shows the cards unpinned', async () => {
    mockIPC(
      (cmd) => {
        if (cmd === 'list_sessions') return listed;
        // oxlint-disable-next-line typescript/only-throw-error
        if (cmd === 'list_pinned_projects') throw { kind: 'storage', message: 'disk I/O error' };
        return undefined;
      },
      { shouldMockEvents: true },
    );
    const view = await render();
    expect(view.find('[data-test="pin-error"]').text()).toBe(
      'Pinned projects could not be read: disk I/O error',
    );
    expect(names(view)).toEqual(['alpha', 'beta', 'gamma', 'No project folder']);
  });

  it('clears a failure as soon as the next change starts', async () => {
    let failing = true;
    mockIPC(
      (cmd) => {
        if (cmd === 'list_sessions') return listed;
        if (cmd === 'list_pinned_projects') return [];
        if (cmd === 'pin_project') {
          // oxlint-disable-next-line typescript/only-throw-error
          if (failing) throw { kind: 'storage', message: 'disk full' };
          // The retry never answers: only its start can clear the failure.
          return new Promise<never>(() => {});
        }
        return undefined;
      },
      { shouldMockEvents: true },
    );
    const view = await render();
    await pinButtonOf(view, 'gamma').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="pin-error"]').text()).toBe(
      'The project could not be pinned or unpinned: disk full',
    );
    failing = false;
    await pinButtonOf(view, 'gamma').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="pin-error"]').exists()).toBe(false);
  });
});
