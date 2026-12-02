import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { hover, openTooltipText, unhover } from '@nakama/ui/test-utils/tooltip';
import { resetTooltips } from '@nakama/ui/tooltip/controller';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { events, type SessionStatus, type SessionSummary } from '../../bindings';
import { agoUs, folder, HOME, NOW_MS, summary } from './fixtures';
import ProjectsSection from './ProjectsSection.vue';
import { HOLD_MAX_MS } from './useExpiryHold';

/** Unread and tool labels in Projects (HOM-5, PRD 07 FR-5a, the SHL-D2 board). */

const OMEGA = '/srv/omega';
let listed: SessionSummary[] = [];
/** The arguments of every `mark_session_read` call. */
let marked: unknown[] = [];
let markFails = false;
/** `mark_session_read` never answers. */
let markHangs = false;
let wrapper: VueWrapper | null = null;

function mockBackend(): void {
  mockIPC(
    (cmd, args) => {
      if (cmd === 'list_sessions') return listed;
      if (cmd === 'plugin:path|resolve_directory') return HOME;
      if (cmd === 'list_pinned_projects') return [];
      if (cmd === 'mark_session_read') {
        marked.push(args);
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        if (markFails) throw { kind: 'storage', message: 'disk full' };
        if (markHangs) return new Promise<never>(() => {});
        return null;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
}

async function render(): Promise<VueWrapper> {
  wrapper = mount(ProjectsSection, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

/** Unread in omega, its last message (and the turn that posted it) `seconds` ago. */
const unread = (id: string, seconds: number, overrides: Partial<SessionSummary> = {}) =>
  summary(id, {
    ...folder(OMEGA),
    status: 'idle',
    status_since: agoUs(seconds),
    last_message_at: agoUs(seconds),
    unread: true,
    title: `Unread ${id}`,
    ...overrides,
  });
const omega = (id: string, status: SessionStatus, seconds: number) =>
  summary(id, {
    ...folder(OMEGA),
    status,
    status_since: agoUs(seconds),
    title: `${status} ${id}`,
  });

/** One card: a session in each status, two Unread (`newer` has the newest message). */
const card = (): SessionSummary[] => [
  omega('ended', 'ended', 30),
  omega('idle', 'idle', 10),
  unread('older', 300),
  unread('newer', 60),
  omega('working', 'working', 600),
  omega('needs', 'needs_you', 900),
];

const titles = (view: VueWrapper) =>
  view.findAll('[data-test="session-title"]').map((title) => title.text());
const pills = (view: VueWrapper) =>
  view.findAll('[data-test="session-row"] .pill').map((pill) => pill.text());

/** The row line (link and Mark as read) of the session titled `title`. */
function lineOf(view: VueWrapper, title: string) {
  const line = view
    .findAll('[data-test="session-line"]')
    .find((found) => found.find('[data-test="session-title"]').text() === title);
  if (!line) throw new Error(`no row ${title}`);
  return line;
}
const markButtonOf = (view: VueWrapper, title: string) =>
  lineOf(view, title).find<HTMLButtonElement>('[data-test="mark-read"]');

/** `sessions` changed in the backend, as `sessions_changed` reports them. */
async function changed(...sessions: SessionSummary[]): Promise<void> {
  await events.sessionsChanged.emit({ sessions });
  await flushPromises();
}

/** Advances the clock by `seconds`, moving the pointer over Projects every 5 seconds. */
async function moveFor(view: VueWrapper, seconds: number): Promise<void> {
  for (let elapsed = 0; elapsed < seconds; elapsed += 5) {
    vi.advanceTimersByTime(5_000);
    // oxlint-disable-next-line no-await-in-loop -- one step of the clock at a time
    await view.trigger('pointermove');
  }
  await flushPromises();
}

beforeEach(() => {
  listed = card();
  marked = [];
  markFails = false;
  markHangs = false;
  vi.useFakeTimers({ now: NOW_MS, toFake: ['Date', 'setInterval', 'clearInterval'] });
  mockBackend();
});

afterEach(() => {
  resetTooltips();
  wrapper?.unmount();
  wrapper = null;
  clearMocks();
  vi.useRealTimers();
});

describe('Unread rows', () => {
  it('orders a card Needs you, Working, Unread (newest message first), Idle, Ended', async () => {
    const view = await render();
    expect(titles(view)).toEqual([
      'needs_you needs',
      'working working',
      'Unread newer',
      'Unread older',
      'idle idle',
      'ended ended',
    ]);
    expect(pills(view)).toEqual(['Needs you', 'Working', 'Unread', 'Unread', 'Idle', 'Ended']);
    expect(view.find('[data-test="project-summary"]').text()).toBe(
      '1 needs you · 1 working · 2 unread · 1 idle · 1 ended',
    );
  });

  it('marks Unread with a semibold title, and only Unread rows', async () => {
    const view = await render();
    const bold = view
      .findAll('[data-test="session-title"]')
      .filter((title) => title.classes('row-title--unread'))
      .map((title) => title.text());
    expect(bold).toEqual(['Unread newer', 'Unread older']);
  });

  it('gives each Unread row, and only those, a Mark as read button named for the row', async () => {
    const view = await render();
    const buttons = view.findAll<HTMLButtonElement>('[data-test="mark-read"]');
    expect(buttons.map((button) => button.text())).toEqual(['Mark as read', 'Mark as read']);
    expect(buttons.map((button) => button.attributes('aria-label'))).toEqual([
      'Mark as read: Unread newer',
      'Mark as read: Unread older',
    ]);
    for (const button of buttons) {
      expect(button.element.tagName).toBe('BUTTON');
      expect(button.attributes('type')).toBe('button');
      // After the row's link, not inside it: Tab reaches it, and it is no part of the link.
      expect(button.element.closest('a')).toBeNull();
    }
    // The time is beside it, in one place; it shows while the row is not hovered or focused.
    const end = lineOf(view, 'Unread newer').find('.row-end');
    expect(end.find('[data-test="session-time"]').exists()).toBe(true);
  });

  it('marks a session read through the message its row showed', async () => {
    const view = await render();
    await markButtonOf(view, 'Unread older').trigger('click');
    await flushPromises();
    expect(marked).toEqual([{ key: { source: 'claude-code', id: 'older' }, through: agoUs(300) }]);

    // A newer message arrives (still Unread): the row now shows it, and marks through it.
    await changed(unread('older', 300, { last_message_at: agoUs(20) }));
    await markButtonOf(view, 'Unread older').trigger('click');
    await flushPromises();
    expect(marked.at(-1)).toEqual({
      key: { source: 'claude-code', id: 'older' },
      through: agoUs(20),
    });
  });

  it('says when marking read failed', async () => {
    markFails = true;
    const view = await render();
    await markButtonOf(view, 'Unread newer').trigger('click');
    await flushPromises();
    const alert = view.find('[data-test="mark-error"]');
    expect(alert.attributes('role')).toBe('alert');
    expect(alert.text()).toBe('The session could not be marked read: disk full');

    // Trying again clears it at once, before the backend answers.
    markFails = false;
    markHangs = true;
    await markButtonOf(view, 'Unread newer').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="mark-error"]').exists()).toBe(false);
  });

  it('shows how long ago the newest message came, the time it is sorted by', async () => {
    listed = [unread('late', 600, { last_message_at: agoUs(20 * 60) })];
    const view = await render();
    const time = lineOf(view, 'Unread late').find(
      '[data-test="session-time"] [aria-hidden="true"]',
    );
    expect(time.text()).toBe('20m');
  });

  it('moves focus to the row link when the button it was on goes', async () => {
    const view = await render();
    const button = markButtonOf(view, 'Unread newer');
    button.element.focus();
    await view.trigger('focusin');
    await button.trigger('click');
    await changed({ ...unread('newer', 60), unread: false });
    await flushPromises();
    expect(markButtonOf(view, 'Unread newer').exists()).toBe(false);
    const link = lineOf(view, 'Unread newer').find('[data-test="session-row"]').element;
    expect(document.activeElement).toBe(link);
  });

  it('keeps a row just read in its place while the pointer is in Projects', async () => {
    const view = await render();
    await view.trigger('pointerenter');
    await markButtonOf(view, 'Unread newer').trigger('click');
    await changed({ ...unread('newer', 60), unread: false });
    // It reads Idle now, in the place it had.
    expect(titles(view)).toEqual([
      'needs_you needs',
      'working working',
      'Unread newer',
      'Unread older',
      'idle idle',
      'ended ended',
    ]);
    expect(pills(view)[2]).toBe('Idle');
    expect(view.find('[data-test="project-summary"]').text()).toBe(
      '1 needs you · 1 working · 1 unread · 2 idle · 1 ended',
    );

    // The pointer leaves: it moves down among the Idle rows (newest first).
    await view.trigger('pointerleave');
    await flushPromises();
    expect(titles(view)).toEqual([
      'needs_you needs',
      'working working',
      'Unread older',
      'idle idle',
      'Unread newer',
      'ended ended',
    ]);
  });

  it(`keeps a row just read in place for ${HOLD_MAX_MS / 1000} seconds at most`, async () => {
    const view = await render();
    await view.trigger('pointerenter');
    await changed({ ...unread('newer', 60), unread: false });
    await moveFor(view, HOLD_MAX_MS / 1000 - 5);
    expect(titles(view).indexOf('Unread newer')).toBe(2);
    await moveFor(view, 5);
    expect(titles(view).indexOf('Unread newer')).toBe(4);
  });

  it('keeps no row in place when it was read with the pointer elsewhere', async () => {
    const view = await render();
    await changed({ ...unread('newer', 60), unread: false });
    expect(titles(view).indexOf('Unread newer')).toBe(4);
    // Nor once the pointer comes in after.
    await view.trigger('pointerenter');
    await flushPromises();
    expect(titles(view).indexOf('Unread newer')).toBe(4);
  });

  it('shows any other change of status at once, held or not', async () => {
    const view = await render();
    await view.trigger('pointerenter');
    // A new prompt: Working, at the top of the Working rows (it has been working for less time).
    await changed({
      ...unread('newer', 60),
      unread: false,
      status: 'working',
      status_since: agoUs(1),
    });
    expect(titles(view).slice(0, 3)).toEqual([
      'needs_you needs',
      'working working',
      'Unread newer',
    ]);
    expect(pills(view)[2]).toBe('Working');
  });

  it(
    'has no axe violations with Unread rows and tool tags',
    { timeout: AXE_TIMEOUT_MS },
    async () => {
      listed = [...card(), unread('tool', 30, { tool: { kind: 'unknown', process_name: 'node' } })];
      const view = await render();
      vi.useRealTimers();
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
  );
});

const withTool = (id: string, tool: SessionSummary['tool']) =>
  summary(id, { ...folder(OMEGA), title: `Tool ${id}`, tool });

/** Each row's visible tool tag, by title; null for none. */
const tags = (view: VueWrapper) =>
  Object.fromEntries(
    view
      .findAll('[data-test="session-row"]')
      .map((row) => [
        row.find('[data-test="session-title"]').text(),
        row.find('[data-test="tool-tag-text"]').exists()
          ? row.find('[data-test="tool-tag-text"]').text()
          : null,
      ]),
  );

describe('tool labels on rows', () => {
  beforeEach(() => {
    listed = [
      withTool('claude', { kind: 'claude_code' }),
      withTool('none', null),
      withTool('cursor', { kind: 'other_agent', name: 'Cursor' }),
      withTool('job', { kind: 'claude_code_background_job' }),
      withTool('long', { kind: 'other_agent', name: 'Some Agent With A Long Name CLI' }),
      withTool('mystery', { kind: 'unknown', process_name: 'node' }),
      summary('oc', {
        ...folder(OMEGA),
        key: { source: 'opencode', id: 'oc' },
        title: 'Tool oc',
        tool: null,
      }),
    ];
  });

  it('shows a tag only when the tool is not Claude Code', async () => {
    const view = await render();
    expect(tags(view)).toEqual({
      'Tool claude': null,
      'Tool none': null,
      'Tool cursor': 'Cursor',
      'Tool job': 'Background job',
      'Tool long': 'Some Agent With…',
      'Tool mystery': 'Unknown tool',
      // Another integration, before it names its tool.
      'Tool oc': 'OpenCode',
    });
  });

  it('is the filled tag at the start of the meta line, before the outlined worktree tag', async () => {
    listed = [
      summary('devin', {
        ...folder(OMEGA),
        tool: { kind: 'other_agent', name: 'Devin' },
        project: { key: OMEGA, path: OMEGA, worktree: { name: 'omega-auth', branch: 'feat-auth' } },
      }),
    ];
    const view = await render();
    const line = view.find('[data-test="session-meta-line"]').element;
    const [first, second] = [...line.children];
    expect(first?.matches('[data-test="tool-tag"]')).toBe(true);
    expect(second?.matches('[data-test="session-worktree"]')).toBe(true);
  });

  it('gives screen readers and the tooltip the whole name, and the process of an unknown tool', async () => {
    const view = await render();
    const tag = (title: string) =>
      view
        .findAll('[data-test="session-row"]')
        .find((row) => row.find('[data-test="session-title"]').text() === title)
        ?.find('[data-test="tool-tag"]');
    const long = tag('Tool long');
    expect(long?.find('.visually-hidden').text()).toBe('Some Agent With A Long Name CLI.');
    const mystery = tag('Tool mystery');
    expect(mystery?.find('.visually-hidden').text()).toBe(
      'Unknown tool. Reported by an unrecognized process named node. Not Claude Code.',
    );

    vi.useFakeTimers({
      now: NOW_MS,
      toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'],
    });
    if (!long || !mystery) throw new Error('no tags');
    hover(long.element);
    expect(openTooltipText()).toBe('Some Agent With A Long Name CLI');
    unhover(long.element);
    hover(mystery.element);
    expect(openTooltipText()).toBe(
      'Unknown tool. Reported by an unrecognized process named node. Not Claude Code.',
    );
    unhover(mystery.element);
    // A name that fits needs no tooltip.
    const cursor = tag('Tool cursor');
    if (!cursor) throw new Error('no tag');
    hover(cursor.element);
    expect(openTooltipText()).toBeNull();
  });
});
