import { setTheme } from '@nakama/ui/styles/theme';
import { AXE_TIMEOUT_MS, axeViolations } from '@nakama/ui/test-utils/axe';
import {
  fakeTooltipTimers,
  hover,
  openTooltip,
  openTooltipText,
  setTruncated,
  unhover,
} from '@nakama/ui/test-utils/tooltip';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { computeAccessibleName } from 'dom-accessibility-api';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  type ConfirmOutcome,
  type ConnectionStatus,
  events,
  type SessionKey,
  type SessionSummary,
} from '../bindings';
import { connectReview, status } from '../screens/connect/fixtures';
import { summary } from '../screens/home/fixtures';
import { mountApp } from '../test-utils/app';
import { sessionPath } from './router';
import { startShell } from './startup';
import { STORAGE_KEYS } from './storage';

let wrapper: VueWrapper | null = null;
/** The session a notification click left for the window to open; handed out once. */
let opened: SessionKey | null = null;
/** Runs once, right after the window's next look for a clicked session. */
let afterTake: (() => void) | null = null;
let confirm: () => ConfirmOutcome | Promise<ConfirmOutcome> = () => ({
  outcome: 'applied',
  status: status('connected'),
});

/** A status with hooks blocked by a managed policy (INS-5). */
function blockedStatus(): ConnectionStatus {
  return {
    ...status('connected'),
    blocked: [
      {
        reason: 'managed_hooks_only',
        source: '/Library/Application Support/ClaudeCode/managed-settings.json',
        message: 'A managed policy allows only managed hooks.',
      },
    ],
  };
}

function mockBackend(
  state: ConnectionStatus['state'] | ConnectionStatus = 'connected',
  sessions: SessionSummary[] = [],
): void {
  mockIPC(
    (cmd) => {
      switch (cmd) {
        case 'list_pinned_projects':
          return [];
        case 'list_sessions':
          return sessions;
        case 'installer_status':
          return typeof state === 'string' ? status(state) : state;
        case 'installer_preview':
          return connectReview();
        case 'installer_confirm':
          return confirm();
        // A notification click goes the way of the menu bar popover's: a destination.
        case 'take_destination': {
          const session = opened;
          opened = null;
          const then = afterTake;
          afterTake = null;
          then?.();
          return session ? { kind: 'session', session } : null;
        }
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

async function render(path = '/') {
  const mounted = await mountApp(path);
  ({ wrapper } = mounted);
  return mounted;
}

/** A launch's URL and history, recording the route the shell starts on. */
function launch(url: string) {
  const replaceState = vi.fn<History['replaceState']>();
  startShell(new URL(url), { state: null, replaceState });
  return replaceState.mock.calls.map((call) => call[2]);
}

/** Unmounts the window, as quitting does, and starts it again from what it saved. */
async function restart(path = '/') {
  wrapper?.unmount();
  wrapper = null;
  setTheme('system');
  launch('tauri://localhost/');
  return render(path);
}

/** The footer row's lines: name, state, and the action when there is one. */
function sourceText(view: VueWrapper): string[] {
  return view
    .findAll(
      '[data-test="sources"] .source-name, [data-test="sources"] .source-detail, [data-test="sources"] .source-action',
    )
    .map((part) => part.text());
}

function heading(view: VueWrapper): string {
  return view.find('main h1').text();
}

function current(view: VueWrapper): string[] {
  // The sections marked current, by their label (Home's link also holds its count).
  return view
    .findAll('[data-test="sidebar"] [aria-current="page"]')
    .map((link) => computeAccessibleName(link.element).split(',')[0] ?? '');
}

/** The sidebar's elements in order, with what identifies them, to compare two layouts. */
function sidebarOutline(view: VueWrapper): string[] {
  // Tooltips live at the end of the sidebar (its landmark) only while it is a rail.
  return [
    ...view.find('[data-test="sidebar"]').element.querySelectorAll('*:not([data-test="tooltip"])'),
  ].map(
    (element) =>
      `${element.tagName}.${element.getAttribute('data-test') ?? ''}.${element.className}`,
  );
}

describe('the window shell', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    resetTooltips();
    vi.restoreAllMocks();
    opened = null;
    afterTake = null;
    vi.useRealTimers();
    confirm = () => ({ outcome: 'applied', status: status('connected') });
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
    localStorage.clear();
    setTheme('system');
  });

  it.each([
    ['/', 'Home', 'Home'],
    ['/summary', 'Summary', 'Summary'],
    ['/agents', 'Agents', 'Agents'],
    ['/usage', 'Usage', 'Usage'],
    ['/stats', 'Stats', 'Stats'],
    ['/settings', 'Settings', 'Settings'],
    ['/connect', 'Connect Claude Code', 'Settings'],
  ])(
    'renders %s inside the shell, with no axe violations in either theme',
    async (path, title, section) => {
      // A session that needs you, so Home's badge and its name are checked too.
      mockBackend('connected', [summary('a', { status: 'needs_you' })]);
      const { wrapper: view } = await render(path);

      expect(view.find('[data-test="sidebar"]').exists()).toBe(true);
      expect(heading(view)).toBe(title);
      expect(current(view)).toEqual([section]);
      expect(await axeViolations(document.body)).toEqual([]);

      // And as a rail, with a tooltip open: it stays inside a landmark.
      await view.find('[data-test="sidebar-toggle"]').trigger('click');
      await flushPromises();
      fakeTooltipTimers();
      hover(view.find('[data-test="nav-home"]').element);
      expect(openTooltipText()).toBe('Home, 1 session needs you');
      vi.useRealTimers();
      expect(await axeViolations(document.body)).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('moves between screens after Home showed tooltips, and every screen renders', async () => {
    const errors: unknown[] = [];
    const onError = (event: ErrorEvent): void => {
      errors.push(event.error);
    };
    window.addEventListener('error', onError);
    const logged = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      mockBackend('connected', [
        summary('long', { status: 'needs_you', title: 'A long title '.repeat(12) }),
        summary('b', { status: 'working' }),
      ]);
      const { wrapper: view } = await render();
      fakeTooltipTimers();
      const title = view.find('[data-test="session-title"]').element;
      setTruncated(title, true);
      hover(title);
      expect(openTooltipText()).toContain('A long title');
      vi.useRealTimers();

      for (const [link, h1] of [
        ['nav-summary', 'Summary'],
        ['nav-settings', 'Settings'],
        ['nav-home', 'Home'],
        ['nav-stats', 'Stats'],
        ['nav-home', 'Home'],
      ] as const) {
        // oxlint-disable-next-line no-await-in-loop -- one navigation after the other
        await view.find(`[data-test="${link}"]`).trigger('click');
        // oxlint-disable-next-line no-await-in-loop -- one navigation after the other
        await flushPromises();
        expect(heading(view)).toBe(h1);
      }
      expect(errors).toEqual([]);
      expect(logged).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener('error', onError);
      logged.mockRestore();
    }
  });

  it('focuses the main area at launch and after each route change, so the keyboard scrolls it', async () => {
    mockBackend();
    const { wrapper: view } = await render();
    const main = view.find('main').element;
    expect(main.getAttribute('tabindex')).toBe('-1');
    expect(document.activeElement).toBe(main);

    const link = view.find('[data-test="nav-stats"]');
    if (!(link.element instanceof HTMLElement)) throw new Error('no Stats link');
    link.element.focus();
    await link.trigger('click');
    await flushPromises();
    expect(heading(view)).toBe('Stats');
    expect(document.activeElement).toBe(view.find('main').element);
  });

  it('leaves focus where a screen puts it inside the main area', async () => {
    mockBackend('not_connected');
    const { wrapper: view } = await render();
    await view.find('[data-test="sidebar-connect"]').trigger('click');
    await flushPromises();
    // The Connect review focuses its own heading; the shell does not take it away.
    expect(document.activeElement).toBe(view.find('main h1').element);
  });

  it('returns focus to the main area when a dialog had no opener', async () => {
    mockBackend('connected');
    const { wrapper: view } = await render();
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    expect(document.activeElement).toBe(document.body);

    await events.connectionMenuPicked.emit({ action: 'disconnect' });
    await flushPromises();
    expect(document.querySelector('[data-test="disconnect-dialog"]')).not.toBeNull();
    await view.find('[data-test="cancel"]').trigger('click');
    await flushPromises();
    expect(document.activeElement).toBe(view.find('main').element);
  });

  it('says what is coming on the screens later plans build', async () => {
    mockBackend();
    const { wrapper: view } = await render('/usage');

    expect(view.find('[data-test="placeholder-usage"]').text()).toContain(
      'API-equivalent cost estimate',
    );
  });

  it('opens the session a notification click launched Nakama for', async () => {
    mockBackend();
    opened = { source: 'claude-code', id: 'clicked' };
    const { wrapper: view, router } = await render('/settings');
    await flushPromises();

    expect(router.currentRoute.value.fullPath).toBe(sessionPath('claude-code', 'clicked'));
    expect(view.find('[data-test="agents-screen"]').exists()).toBe(true);
    expect(current(view)).toEqual(['Agents']);
  });

  it('does not miss a click that lands right after its first look', async () => {
    mockBackend();
    // A real listener takes a round trip to register; the mock's is at once.
    const listen = events.destinationRequested.listen;
    vi.spyOn(events.destinationRequested, 'listen').mockImplementation(async (callback) => {
      await new Promise<void>((resolve) => {
        setTimeout(resolve, 0);
      });
      return listen(callback);
    });
    // The click comes after the window looked (and found none): only its event tells.
    afterTake = () => {
      opened = { source: 'claude-code', id: 'raced' };
      void events.destinationRequested.emit();
    };
    const { router } = await render('/');
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe(sessionPath('claude-code', 'raced'));
  });

  it('opens the session of a notification clicked while it runs, once', async () => {
    mockBackend();
    const { wrapper: view, router } = await render('/');
    opened = { source: 'claude-code', id: 'later' };
    await events.destinationRequested.emit();
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe(sessionPath('claude-code', 'later'));

    // A second event for a click already handled leaves the screen as it is.
    await router.push('/');
    await events.destinationRequested.emit();
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe('/');
    expect(heading(view)).toBe('Home');
  });

  it('opens a session route from a deep link, under Agents', async () => {
    mockBackend('connected', [summary('session-1', { title: 'Linked session' })]);
    const { wrapper: view } = await render(sessionPath('claude-code', 'session-1'));

    expect(heading(view)).toBe('Agents');
    expect(current(view)).toEqual(['Agents']);
    expect(view.find('[aria-current="page"][data-test="agent-row"]').text()).toContain(
      'Linked session',
    );
    expect(view.find('[data-test="conversation-title"]').text()).toBe('Linked session');
  });

  it('opens Home for a route it does not know', async () => {
    mockBackend();
    const { wrapper: view } = await render('/no-such-screen');

    expect(heading(view)).toBe('Home');
  });

  it('moves between screens from the sidebar', async () => {
    mockBackend();
    const { wrapper: view, router } = await render();

    await view.find('[data-test="nav-stats"]').trigger('click');
    await flushPromises();
    expect(router.currentRoute.value.fullPath).toBe('/stats');
    expect(heading(view)).toBe('Stats');
    expect(current(view)).toEqual(['Stats']);

    await view.find('[data-test="nav-settings"]').trigger('click');
    await flushPromises();
    expect(heading(view)).toBe('Settings');
  });

  it('reaches every sidebar control with Tab, in order, as real links and buttons', async () => {
    mockBackend('not_connected');
    const { wrapper: view } = await render();

    const focusable = [
      ...view
        .find('[data-test="sidebar"]')
        .element.querySelectorAll<HTMLElement>('a[href], button'),
    ];
    expect(focusable.map((element) => computeAccessibleName(element))).toEqual([
      'Home',
      'Summary',
      'Agents',
      'Usage',
      'Stats',
      'Claude Code Not connected Connect Claude Code',
      'Settings',
      'Collapse sidebar',
    ]);
    for (const element of focusable) {
      // No element is taken out of, or reordered in, the Tab sequence.
      expect(element.getAttribute('tabindex')).toBeNull();
      element.focus();
      expect(document.activeElement).toBe(element);
    }
    const links = focusable.filter((element) => element instanceof HTMLAnchorElement);
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/',
      '/summary',
      '/agents',
      '/usage',
      '/stats',
      '/connect',
      '/settings',
    ]);
  });

  it('collapses to an icon rail and keeps the choice after a restart', async () => {
    mockBackend();
    const { wrapper: view } = await render();
    const toggle = () => view.find('[data-test="sidebar-toggle"]');
    // One signal: the name says what pressing it does (no aria-expanded to contradict it).
    expect(computeAccessibleName(toggle().element)).toBe('Collapse sidebar');
    expect(toggle().attributes('aria-expanded')).toBeUndefined();

    await toggle().trigger('click');
    await flushPromises();
    expect(view.find('.sidebar--rail').exists()).toBe(true);
    expect(computeAccessibleName(toggle().element)).toBe('Expand sidebar');
    // Icons only: each link's name is its tooltip, once.
    expect(computeAccessibleName(view.find('[data-test="nav-usage"]').element)).toBe('Usage');

    const restarted = (await restart()).wrapper;
    expect(restarted.find('.sidebar--rail').exists()).toBe(true);
    await restarted.find('[data-test="sidebar-toggle"]').trigger('click');
    expect(localStorage.getItem(STORAGE_KEYS.sidebarCollapsed)).toBe('false');
  });

  it('keeps every row in place: collapsing changes only width and text', async () => {
    mockBackend('connected', [summary('a', { status: 'needs_you' })]);
    const { wrapper: view } = await render();
    const expanded = sidebarOutline(view);

    await view.find('[data-test="sidebar-toggle"]').trigger('click');
    const collapsed = sidebarOutline(view);
    // The same elements in the same order: nothing is added, removed or moved, so no row can
    // shift up or down. Only the sidebar's own class changes.
    expect(collapsed.map((line) => line.replace(' sidebar--rail', ''))).toEqual(expanded);

    // The toggle is the last control, at the bottom with Settings.
    const controls = view.find('[data-test="sidebar"]').findAll('a[href], button');
    expect(controls.map((control) => control.attributes('data-test'))).toEqual([
      'nav-home',
      'nav-summary',
      'nav-agents',
      'nav-usage',
      'nav-stats',
      'nav-settings',
      'sidebar-toggle',
    ]);
    // The footer fades but stays readable in the rail; only its link leaves the Tab order.
    expect(view.find('[data-test="sources-section"]').classes()).not.toContain('fade--hide');
  });

  it('names each icon with a tooltip in the rail, and shows none when expanded', async () => {
    mockBackend('connected', [summary('a', { status: 'needs_you' })]);
    const { wrapper: view } = await render();
    fakeTooltipTimers();
    const link = (section: string) => view.find(`[data-test="nav-${section}"]`).element;

    hover(link('stats'));
    expect(openTooltipText()).toBeNull();
    expect(link('stats').hasAttribute('aria-labelledby')).toBe(false);
    unhover(link('stats'));

    await view.find('[data-test="sidebar-toggle"]').trigger('click');
    hover(link('stats'));
    expect(openTooltipText()).toBe('Stats');
    expect(computeAccessibleName(link('stats'))).toBe('Stats');
    unhover(link('stats'));

    hover(link('home'));
    expect(openTooltipText()).toBe('Home, 1 session needs you');
    expect(computeAccessibleName(link('home'))).toBe('Home, 1 session needs you');

    // Expanding again closes it: the labels are back.
    vi.useRealTimers();
    await view.find('[data-test="sidebar-toggle"]').trigger('click');
    expect(openTooltipText()).toBeNull();
  });

  it('keeps the appearance choice after a restart', async () => {
    mockBackend();
    const { wrapper: view } = await render('/settings');

    await view.find('[data-test="appearance-dark"]').setValue(true);
    expect(document.documentElement.dataset['theme']).toBe('dark');

    const restarted = (await restart('/settings')).wrapper;
    expect(document.documentElement.dataset['theme']).toBe('dark');
    const dark = restarted.find('[data-test="appearance-dark"]').element;
    expect(dark instanceof HTMLInputElement && dark.checked).toBe(true);
  });

  it('reopens on the last screen shown, unless opened on a route', async () => {
    mockBackend();
    const { router } = await render();
    await router.push(sessionPath('claude-code', 'session-1'));
    // Connect is a one-off flow: reopening goes back to the screen before it.
    await router.push('/connect');

    expect(launch('tauri://localhost/')).toEqual(['#/agents/claude-code/session-1']);
    expect(launch('tauri://localhost/#/')).toEqual(['#/agents/claude-code/session-1']);
    // Opened on a route (a deep link): that route wins.
    expect(launch('tauri://localhost/#/stats')).toEqual([]);
  });

  it('shows the Needs you count on Home', async () => {
    mockBackend('connected', [
      summary('a', { status: 'needs_you' }),
      summary('b', { status: 'needs_you' }),
      summary('c', { status: 'working' }),
      summary('d', { status: 'idle' }),
    ]);
    const { wrapper: view } = await render('/stats');

    expect(view.find('[data-test="needs-you-badge"]').attributes('data-count')).toBe('2');
    expect(computeAccessibleName(view.find('[data-test="nav-home"]').element)).toBe(
      'Home, 2 sessions need you',
    );
  });

  it('caps the badge at 99+, while the name keeps the exact count', async () => {
    mockBackend(
      'connected',
      Array.from({ length: 122 }, (_, index) => summary(`n${index}`, { status: 'needs_you' })),
    );
    const { wrapper: view } = await render('/stats');

    expect(view.find('[data-test="needs-you-badge"]').attributes('data-count')).toBe('99+');
    expect(computeAccessibleName(view.find('[data-test="nav-home"]').element)).toBe(
      'Home, 122 sessions need you',
    );
  });

  it('shows no badge when nothing needs you', async () => {
    mockBackend('connected', [summary('d', { status: 'idle' })]);
    const { wrapper: view } = await render();

    expect(view.find('[data-test="needs-you-badge"]').exists()).toBe(false);
    expect(computeAccessibleName(view.find('[data-test="nav-home"]').element)).toBe('Home');
  });

  it('lists Claude Code under Connected with a green dot once it is connected', async () => {
    mockBackend('connected');
    const { wrapper: view } = await render();

    expect(sourceText(view)).toEqual(['Claude Code', 'Connected · hooks']);
    const dot = view.find('[data-test="connection-dot"]');
    expect(dot.attributes('data-tone')).toBe('connected');
    expect(dot.attributes('data-shape')).toBe('solid');
    expect(dot.attributes('aria-hidden')).toBe('true');
    expect(view.find('[data-test="sidebar-connect"]').exists()).toBe(false);
  });

  it.each([
    ['not_connected', 'Not connected', 'off', 'ring', 'Connect Claude Code'],
    ['needs_repair', 'Needs attention', 'attention', 'ring-dot', 'Review and reconnect'],
  ] as const)(
    'shows %s with its own dot, and its row opens the Connect review',
    async (state, detail, tone, shape, action) => {
      mockBackend(state);
      const { wrapper: view } = await render('/stats');

      const row = view.find('[data-test="sidebar-connect"]');
      expect(sourceText(view)).toEqual(['Claude Code', detail, action]);
      expect(row.find('[data-test="connection-dot"]').attributes('data-tone')).toBe(tone);
      expect(row.find('[data-test="connection-dot"]').attributes('data-shape')).toBe(shape);
      await row.trigger('click');
      await flushPromises();
      expect(heading(view)).toBe('Connect Claude Code');
    },
  );

  it('shows a connected Claude Code that is not reporting in the footer and on Home', async () => {
    mockBackend({
      ...status('connected'),
      reporting: { state: 'not_reporting', message: 'Run /doctor in Claude Code.' },
    });
    const { wrapper: view } = await render('/');

    expect(sourceText(view)).toEqual(['Claude Code', 'May not be reporting']);
    const dot = view.find('[data-test="sources"] [data-test="connection-dot"]');
    expect(dot.attributes('data-tone')).toBe('attention');
    expect(dot.attributes('data-shape')).toBe('ring-dot');
    expect(view.find('[data-test="not-reporting"]').text()).toContain('/doctor');
  });

  it('shows hooks blocked by a setting in amber, over a connected state', async () => {
    mockBackend(blockedStatus());
    const { wrapper: view } = await render('/stats');

    const row = view.find('[data-test="sidebar-connect"]');
    expect(sourceText(view)).toEqual(['Claude Code', 'Hooks blocked', 'Review']);
    expect(row.find('[data-test="connection-dot"]').attributes('data-tone')).toBe('attention');
    await row.trigger('click');
    await flushPromises();
    expect(heading(view)).toBe('Connect Claude Code');
  });

  it.each([
    ['connected', 'Claude Code connected'],
    ['not_connected', 'Claude Code not connected. Connect Claude Code'],
    ['needs_repair', 'Claude Code needs attention. Review and reconnect'],
  ] as const)(
    'keeps the %s dot in the rail, named once, with a tooltip',
    async (state, tooltip) => {
      mockBackend(state);
      const { wrapper: view } = await render();
      await view.find('[data-test="sidebar-toggle"]').trigger('click');
      await flushPromises();

      // The same row: the dot stays (only the text fades), so it is never hidden from anyone.
      const dot = view.find('[data-test="connection-dot"]');
      expect(dot.exists()).toBe(true);
      const row = dot.element.closest<HTMLElement>('.source');
      if (!row) throw new Error('the dot has no row');
      expect(row.closest('[aria-hidden="true"], [hidden], [inert]')).toBeNull();
      expect(row.textContent).toContain('Claude Code');

      fakeTooltipTimers();
      hover(row);
      expect(openTooltipText()).toBe(tooltip);
      // The tooltip repeats the row's own text, so assistive technology hears it once.
      expect(openTooltip()?.getAttribute('aria-hidden')).toBe('true');
      vi.useRealTimers();
      expect(await axeViolations(document.body)).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );

  it('keeps the review open while a confirm runs, even from the sidebar', async () => {
    const pending = Promise.withResolvers<ConfirmOutcome>();
    confirm = () => pending.promise;
    mockBackend('not_connected');
    const { wrapper: view } = await render('/connect');

    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    await view.find('[data-test="nav-stats"]').trigger('click');
    await flushPromises();
    expect(heading(view)).toBe('Connect Claude Code');

    pending.resolve({ outcome: 'applied', status: status('connected') });
    await flushPromises();
    expect(heading(view)).toBe('Home');
    expect(sourceText(view)).toEqual(['Claude Code', 'Connected · hooks']);
  });

  it('clears the Connect notice once you leave Home', async () => {
    mockBackend('not_connected');
    const { wrapper: view } = await render('/connect');
    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="home-notice"]').exists()).toBe(true);

    await view.find('[data-test="nav-summary"]').trigger('click');
    await flushPromises();
    await view.find('[data-test="nav-home"]').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="home-notice"]').exists()).toBe(false);
  });
});
