import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { events, type SessionSummary } from '../../bindings';
import { axeViolations, rootElement } from '../../test-utils/axe';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import type { ConnectionState } from './projects';
import ProjectsSection from './ProjectsSection.vue';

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

describe('ProjectsSection', () => {
  beforeEach(() => {
    listed = fixture();
    listCalls = 0;
    // Only the clock is fake: promises and Vue Test Utils' flushPromises keep real timers.
    vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  });

  afterEach(() => {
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

  it("labels rows in a repository's worktrees, in the repository's card", async () => {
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
  });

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
    expect(empty.find('.projects-empty-title').text()).toBe('Nothing connected');
    expect(empty.find('[data-test="projects-empty-note"]').exists()).toBe(false);
  });

  it('drops the connection note once Claude Code is known to be connected', async () => {
    listed = [];
    mockBackend();
    const view = await render({ connection: 'connected' });

    expect(view.find('.projects-empty-title').text()).toBe('No sessions yet');
    expect(view.find('[data-test="projects-empty-note"]').exists()).toBe(false);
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

    const focusable = [
      ...root.querySelectorAll<HTMLElement>('a[href], button, input, select, textarea, [tabindex]'),
    ];
    // Nothing reorders Tab with a positive tabindex, and the rows are the only stops.
    expect(focusable.every((element) => element.tabIndex <= 0)).toBe(true);
    expect(focusable.map((element) => element.dataset.test)).toEqual(
      Array.from({ length: 9 }, () => 'session-row'),
    );
    expect(
      focusable.map((element) => element.querySelector('[data-test="session-title"]')?.textContent),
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

  it('has no accessibility violations in either theme', async () => {
    mockBackend();
    const view = await render();
    // axe schedules its work with timers.
    vi.useRealTimers();

    expect(await axeViolations(rootElement(view))).toEqual([]);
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

    it('says how many ended sessions a row leaves out', async () => {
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
    });

    it('has no accessibility violations in either theme', async () => {
      listed = linked();
      mockBackend();
      const view = await render();
      vi.useRealTimers();

      expect(await axeViolations(rootElement(view))).toEqual([]);
    });
  });

  describe('masonry layout', () => {
    /** A ResizeObserver that reports the heights a test gives it. */
    class FakeResizeObserver {
      static latest: FakeResizeObserver | null = null;
      readonly observed = new Set<Element>();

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
    let frames: FrameRequestCallback[] = [];
    function runFrames(): void {
      const due = frames;
      frames = [];
      for (const callback of due) callback(0);
    }

    function observer(): FakeResizeObserver {
      const latest = FakeResizeObserver.latest;
      if (!latest) throw new Error('no ResizeObserver was created');
      return latest;
    }

    /** Each card's height, by project name. */
    let heights: Record<string, number> = {};
    const heightOf = (card: Element): number =>
      heights[card.querySelector('[data-test="project-name"]')?.textContent?.trim() ?? ''] ?? 0;

    beforeEach(() => {
      FakeResizeObserver.latest = null;
      frames = [];
      heights = { alpha: 300, beta: 120, gamma: 60, 'No project folder': 90 };
      vi.stubGlobal('ResizeObserver', FakeResizeObserver);
      vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
        frames.push(callback);
        return frames.length;
      });
      vi.stubGlobal('cancelAnimationFrame', () => undefined);
    });

    afterEach(() => {
      vi.unstubAllGlobals();
    });

    it('spans each card over the rows its height and the gap need', async () => {
      mockBackend();
      const view = await render();
      const grid = view.find('[data-test="projects-grid"]');

      // Before the first measurement the grid is an ordinary one, so cards cannot overlap.
      expect(grid.classes()).not.toContain('is-masonry');
      expect(gridCards(view).map((card) => card.span)).toEqual(['', '', '', '']);

      observer().report(heightOf);
      // Spans are written once, in the next animation frame.
      expect(gridCards(view).map((card) => card.span)).toEqual(['', '', '', '']);
      runFrames();
      await flushPromises();

      expect(grid.classes()).toContain('is-masonry');
      // 4 px rows and a 12 px gap: ceil((height + 12) / 4).
      expect(gridCards(view)).toEqual([
        { name: 'alpha', span: 'span 78' },
        { name: 'beta', span: 'span 33' },
        { name: 'gamma', span: 'span 18' },
        { name: 'No project folder', span: 'span 26' },
      ]);
    });

    it('updates a span when a card changes height, and observes cards as they come', async () => {
      mockBackend();
      const view = await render();
      observer().report(heightOf);
      runFrames();

      // A row wraps or is added: the card grows.
      heights.gamma = 200;
      observer().report(heightOf);
      runFrames();
      expect(gridCards(view).find((card) => card.name === 'gamma')?.span).toBe('span 53');

      // A new project's card is observed and laid out too.
      heights.delta = 44;
      await events.sessionsChanged.emit({
        sessions: [...listed, summary('new', { ...folder('/srv/delta'), title: 'Fix login bug' })],
      });
      await flushPromises();
      observer().report(heightOf);
      runFrames();
      expect(gridCards(view).find((card) => card.name === 'delta')?.span).toBe('span 14');
      expect(observer().observed.size).toBe(5);
    });

    it('keeps the cards in alphabetical DOM order, so Tab and screen readers follow it', async () => {
      // Uneven heights: a masonry library that moved cards to the shortest column would reorder.
      heights = { alpha: 40, beta: 400, gamma: 40, 'No project folder': 40 };
      mockBackend();
      const view = await render();
      observer().report(heightOf);
      runFrames();

      expect(gridCards(view).map((card) => card.name)).toEqual([
        'alpha',
        'beta',
        'gamma',
        'No project folder',
      ]);
      // Only spans are set: no card is placed on a given row or column, or reordered.
      for (const card of view.findAll('[data-test="project"]')) {
        const element = card.element;
        if (!(element instanceof HTMLElement)) throw new TypeError('a card is not an element');
        const style = element.style;
        expect(style.getPropertyValue('grid-row-start')).toBe('');
        expect(style.getPropertyValue('grid-column')).toBe('');
        expect(style.getPropertyValue('order')).toBe('');
      }
    });

    it('has no accessibility violations in either theme once laid out', async () => {
      mockBackend();
      const view = await render();
      observer().report(heightOf);
      runFrames();
      vi.useRealTimers();

      expect(await axeViolations(rootElement(view))).toEqual([]);
    });
  });

  describe('text cut off with an ellipsis', () => {
    const longPath = `${HOME}/work/${'a-very-long-folder-name-'.repeat(4)}app`;
    const longTitle = `Fix login bug ${'and the session timeout '.repeat(6)}`.trim();
    const longCommand = `pnpm test ${'--filter app '.repeat(10)}`.trim();

    function long(): SessionSummary[] {
      return [
        summary('long', {
          ...folder(longPath),
          title: longTitle,
          status: 'working',
          running_tool: { tool_name: 'Bash', summary: longCommand, since: agoUs(5) },
        }),
      ];
    }

    it('shows the full text on hover', async () => {
      listed = long();
      mockBackend();
      const view = await render();

      const name = view.find('[data-test="project-name"]');
      expect(name.attributes('title')).toBe(name.text());
      expect(name.text()).toBe('a-very-long-folder-name-'.repeat(4) + 'app');
      const path = view.find('[data-test="project-path"]');
      expect(path.attributes('title')).toBe(path.text());
      const title = view.find('[data-test="session-title"]');
      expect(title.attributes('title')).toBe(longTitle);
      expect(title.text()).toBe(longTitle);
      const meta = view.find('[data-test="session-meta-line"]');
      expect(meta.attributes('title')).toBe(`Bash · ${longCommand}`);
      expect(view.find('[data-test="session-meta"]').text()).toBe(`Bash · ${longCommand}`);
    });

    it('names the row once: the tooltips add nothing to its accessible name', async () => {
      listed = long();
      mockBackend();
      const view = await render();
      const row = view.find('[data-test="session-row"]');
      // The link's name comes from its text; a descendant's title never adds to it.
      expect(row.attributes('aria-label')).toBeUndefined();
      expect(row.attributes('title')).toBeUndefined();
      vi.useRealTimers();

      expect(await axeViolations(rootElement(view))).toEqual([]);
    });
  });

  it('has no accessibility violations in the empty state', async () => {
    listed = [];
    mockBackend();
    const view = await render();
    vi.useRealTimers();

    expect(await axeViolations(rootElement(view))).toEqual([]);
  });
});
