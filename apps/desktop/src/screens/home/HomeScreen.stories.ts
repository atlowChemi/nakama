import {
  eachFrame,
  hitBox,
  LOAD_MARGIN_MS,
  MIN_HIT_PX,
  outside,
  overlaps,
} from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { events, type SessionStatus, type SessionSummary } from '../../bindings';
import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import HomeScreen from './HomeScreen.vue';

/** Frames to watch after a change: enough for the masonry to settle several times over. */
const SETTLE_FRAMES = 12;

const NAMES = ['atlas', 'birch', 'cedar', 'delta', 'ember', 'fjord', 'grove', 'harbor'];
const TITLES = [
  'Refactor the parser',
  'Add retry logic',
  'Update the docs',
  'Fix a flaky test',
  'Bump dependencies',
  'Write the migration',
  'Review the API',
];
const STATUSES: readonly SessionStatus[] = ['working', 'needs_you', 'idle', 'idle', 'working'];

/** Eight projects of one to six sessions each, so the cards differ in height. */
function manyProjects(): SessionSummary[] {
  return NAMES.flatMap((name, project) =>
    Array.from({ length: ((project * 5) % 6) + 1 }, (_, row) => {
      const status = STATUSES[(project + row) % STATUSES.length]!;
      return summary(`${name}-${row}`, {
        ...folder(`${HOME}/work/${name}`),
        status,
        status_since: agoUs(60 * (row + 1) + project * 7),
        last_event_at: agoUs(30 * (row + 1) + project * 11),
        title: TITLES[(project + row) % TITLES.length]!,
      });
    }),
  );
}

function cards(canvas: HTMLElement): HTMLElement[] {
  return [...canvas.querySelectorAll<HTMLElement>('[data-test="project"]')];
}

function grid(canvas: HTMLElement): HTMLElement {
  const element = canvas.querySelector<HTMLElement>('[data-test="projects-grid"]');
  if (!element) throw new Error('no projects grid');
  return element;
}

/** Problems in one frame: cards overlapping each other, or outside their grid's columns. */
function masonryProblems(canvas: HTMLElement): string[] {
  const all = cards(canvas);
  const box = grid(canvas).getBoundingClientRect();
  return [
    ...overlaps(all),
    ...all
      .filter((card) => {
        const rect = card.getBoundingClientRect();
        return rect.left < box.left - 0.5 || rect.right > box.right + 0.5;
      })
      .map((card) => `${card.textContent?.slice(0, 20) ?? ''} spills past the grid`),
  ];
}

/** Waits for the masonry to measure its cards, then checks every frame for a while. */
async function expectMasonrySettled(canvas: HTMLElement, label: string): Promise<void> {
  await waitFor(() => expect(grid(canvas)).toHaveClass('is-masonry'), { timeout: LOAD_MARGIN_MS });
  const problems = await eachFrame(SETTLE_FRAMES, () => masonryProblems(canvas));
  await expect({ label, problems }).toEqual({ label, problems: [] });
}

/** Sets the width Home lays out in, as a resized window would. */
function resize(canvas: HTMLElement, width: string): void {
  const frame = canvas.querySelector<HTMLElement>('[data-test="home-frame"]');
  if (!frame) throw new Error('no frame');
  frame.style.width = width;
}

/**
 * Home (HOM-1 to HOM-4): the line, the summary counts and the project cards in a masonry, with
 * fixture sessions from a faked backend. The masonry stories check, in real WebKit, that no two
 * cards overlap in any frame: on first layout, at three window widths, and when a card grows.
 */
const meta = {
  title: 'Screens/Home',
  component: HomeScreen,
  args: { connection: 'connected', notice: null },
  parameters: { padded: false },
  beforeEach: () => fakeBackend({ sessions: liveSessions(fixture(), NOW_MS) }),
  render: (args) => ({
    setup: () => () =>
      h('div', { 'data-test': 'home-frame', style: { maxWidth: '100%' } }, [h(HomeScreen, args)]),
  }),
} satisfies Meta<typeof HomeScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Sessions in every status across four projects. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await expectMasonrySettled(canvasElement, 'first layout');
  },
};

/** Eight cards of different heights, at three widths, and one card growing. */
export const Masonry: Story = {
  beforeEach: () => fakeBackend({ sessions: liveSessions(manyProjects(), NOW_MS) }),
  play: async ({ canvasElement }) => {
    await expectMasonrySettled(canvasElement, 'first layout');
    const columns = new Set(cards(canvasElement).map((card) => card.offsetLeft));
    await expect(columns.size).toBeGreaterThan(1);

    for (const width of ['900px', '560px', '100%']) {
      resize(canvasElement, width);
      // oxlint-disable-next-line no-await-in-loop -- one width at a time
      await expectMasonrySettled(canvasElement, `at ${width}`);
    }

    // A card in the first row grows by two sessions: the card below must move down with it, in
    // the very frame it grows.
    const first = cards(canvasElement)[0];
    const name = first?.querySelector('[data-test="project-name"]')?.textContent ?? 'atlas';
    const before = first?.getBoundingClientRect().height ?? 0;
    await events.sessionsChanged.emit({
      sessions: liveSessions(
        [0, 1].map((row) =>
          summary(`${name}-new-${row}`, {
            ...folder(`${HOME}/work/${name}`),
            status: 'working',
            status_since: agoUs(5),
            last_event_at: agoUs(5),
            title: 'Grow this card',
          }),
        ),
        NOW_MS,
      ),
    });
    await waitFor(
      () => expect(cards(canvasElement)[0]?.getBoundingClientRect().height).toBeGreaterThan(before),
      { timeout: LOAD_MARGIN_MS },
    );
    await expectMasonrySettled(canvasElement, 'after a card grew');
  },
};

/** A narrow window: one column, less padding (PRD 07 AC-6). */
export const Narrow: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { 'data-test': 'home-frame', style: { width: '480px' } }, [h(HomeScreen, args)]),
  }),
  play: async ({ canvasElement }) => {
    await expectMasonrySettled(canvasElement, 'narrow');
    const columns = new Set(cards(canvasElement).map((card) => card.offsetLeft));
    await expect(columns.size).toBe(1);
    await expect(outside(grid(canvasElement), cards(canvasElement))).toEqual([]);
  },
};

/**
 * Pinned projects (HOM-6): beta and an idle folder with no session left come first, in pin order;
 * pinning gamma from its button moves it after them.
 */
export const Pinned: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(fixture(), NOW_MS),
      pins: [`${HOME}/work/beta`, `${HOME}/work/quiet`],
    }),
  play: async ({ canvasElement }) => {
    const names = () =>
      cards(canvasElement).map(
        (card) => card.querySelector('[data-test="project-name"]')?.textContent ?? '',
      );
    await waitFor(
      () => expect(names()).toEqual(['beta', 'quiet', 'alpha', 'gamma', 'No project folder']),
      {
        timeout: LOAD_MARGIN_MS,
      },
    );
    const gamma = cards(canvasElement)[3]?.querySelector<HTMLElement>('[data-test="pin-button"]');
    gamma?.click();
    await waitFor(
      () => expect(names()).toEqual(['beta', 'quiet', 'gamma', 'alpha', 'No project folder']),
      {
        timeout: LOAD_MARGIN_MS,
      },
    );
    await expectMasonrySettled(canvasElement, 'after pinning');
  },
};

/** After Connect: a notice to dismiss. */
export const WithNotice: Story = {
  args: { notice: 'Claude Code is connected.' },
  play: async ({ canvasElement }) => {
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="home-notice"]')).not.toBeNull(),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** Connected, but Nakama's hooks are out of date. */
export const NeedsAttention: Story = { args: { connection: 'attention' } };

/** Connected and current, but Claude Code's new sessions send nothing (Q40). */
export const NotReporting: Story = { args: { connection: 'quiet' } };

/** Empty: Claude Code is not connected, so Home offers Connect. */
export const NothingConnected: Story = {
  args: { connection: 'none' },
  beforeEach: () => fakeBackend({ sessions: [] }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="connect-claude-code"]')).not.toBeNull(),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** Empty: connected, before the first session. */
export const NoSessionsYet: Story = { beforeEach: () => fakeBackend({ sessions: [] }) };

/** Empty: the connection is not known yet, so Home adds a note. */
export const NoSessionsYetUnknown: Story = {
  args: { connection: 'unknown' },
  beforeEach: () => fakeBackend({ sessions: [] }),
};

/** Empty: every session ended over an hour ago, so none is on Home. */
export const NoRecentSessions: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(
        [
          summary('old', {
            status: 'ended',
            status_since: agoUs(3 * 3600),
            last_event_at: agoUs(3 * 3600),
            end_reason: 'logout',
            last_event_kind: 'session.ended',
          }),
        ],
        NOW_MS,
      ),
    }),
};

/** The sessions could not be read. */
export const CouldNotRead: Story = {
  beforeEach: () =>
    fakeBackend({ sessionsError: { kind: 'storage', message: 'database is locked' } }),
};

/** Waiting for the first list. */
export const Loading: Story = { beforeEach: () => fakeBackend({ pending: ['list_sessions'] }) };

/** Sessions with Unread messages and tools other than Claude Code, in `~/work/omega` (HOM-5). */
function unreadAndTools(): SessionSummary[] {
  const omega = folder(`${HOME}/work/omega`);
  const at = (id: string, overrides: Partial<SessionSummary>) =>
    summary(id, { ...omega, last_event_at: agoUs(5), ...overrides });
  return [
    at('needs', { status: 'needs_you', status_since: agoUs(720), title: 'Add rate limiting' }),
    at('working', {
      status: 'working',
      status_since: agoUs(180),
      title: 'Fix the flaky login test',
      tool: { kind: 'other_agent', name: 'Cursor' },
    }),
    at('newer', {
      status_since: agoUs(480),
      last_message_at: agoUs(480),
      unread: true,
      title: 'Rate-limit headers in the API docs',
    }),
    at('older', {
      status_since: agoUs(1560),
      last_message_at: agoUs(1560),
      unread: true,
      title: 'Tidy the Storybook stories',
      tool: { kind: 'other_agent', name: 'OpenCode' },
    }),
    at('idle', {
      status_since: agoUs(540),
      title: 'Session refresh tokens',
      tool: { kind: 'other_agent', name: 'Some Agent With A Long Name CLI' },
      project: {
        key: omega.project_dir ?? '',
        path: omega.project_dir ?? '',
        worktree: { name: 'omega-auth', branch: 'feat-auth' },
      },
    }),
    at('job', {
      status: 'working',
      status_since: agoUs(240),
      title: 'Run the end-to-end suite',
      tool: { kind: 'claude_code_background_job' },
      parent: { source: 'claude-code', id: 'idle' },
    }),
    at('ended', {
      status: 'ended',
      status_since: agoUs(2400),
      title: 'Untitled session',
      tool: { kind: 'unknown', process_name: 'node' },
    }),
  ];
}

/** The omega card's rows, top to bottom. */
function omegaRows(canvas: HTMLElement): HTMLElement[] {
  const card = cards(canvas).find(
    (found) => found.querySelector('[data-test="project-name"]')?.textContent === 'omega',
  );
  return [...(card?.querySelectorAll<HTMLElement>('[data-test="session-line"]') ?? [])];
}

const titleOf = (row: HTMLElement) =>
  row.querySelector('[data-test="session-title"]')?.textContent ?? '';

/**
 * Unread and tool labels (HOM-5, the SHL-D2 board): Unread rows after Working and before Idle,
 * with a semibold title; Mark as read in place of the time on focus, with a 44 px hit area; filled
 * tool tags only for tools other than Claude Code, apart from the outlined worktree tag.
 */
export const UnreadAndTools: Story = {
  beforeEach: () =>
    fakeBackend({ sessions: liveSessions([...fixture(), ...unreadAndTools()], NOW_MS) }),
  play: async ({ canvasElement }) => {
    await expectMasonrySettled(canvasElement, 'first layout');
    // The background job, nested under the session that started it, lifts it to the Working
    // rows: a tree sorts by its most urgent session (it has worked longest).
    await expect(omegaRows(canvasElement).map(titleOf)).toEqual([
      'Add rate limiting',
      'Session refresh tokens',
      'Run the end-to-end suite',
      'Fix the flaky login test',
      'Rate-limit headers in the API docs',
      'Tidy the Storybook stories',
      'Untitled session',
    ]);
    const count = canvasElement.querySelector('[data-test="count-idle"]');
    await expect(count?.querySelector('[data-test="count-figure"]')).toHaveTextContent('6');
    await expect(count?.querySelector('[data-test="count-unread"]')).toHaveTextContent('2 unread');

    // The tool tag is filled, the worktree tag outlined: never alike.
    const idle = omegaRows(canvasElement)[1]!;
    const tag = idle.querySelector<HTMLElement>('[data-test="tool-tag"]')!;
    const worktree = idle.querySelector<HTMLElement>('[data-test="session-worktree"]')!;
    await expect(getComputedStyle(tag).backgroundColor).not.toBe('rgba(0, 0, 0, 0)');
    await expect(getComputedStyle(tag).borderTopStyle).toBe('none');
    await expect(getComputedStyle(worktree).borderTopStyle).toBe('solid');

    // Focus shows Mark as read in place of the time, with a 44 px hit area.
    const row = omegaRows(canvasElement)[4]!;
    const button = row.querySelector<HTMLButtonElement>('[data-test="mark-read"]')!;
    const time = row.querySelector<HTMLElement>('.row-end [data-test="session-time"]')!;
    await expect(getComputedStyle(button).opacity).toBe('0');
    // The time and the button share one place: showing the button moves and resizes nothing.
    const parts = [row, ...row.querySelectorAll('a, .pill, [data-test="session-title"]'), button];
    const before = parts.map((part) => part.getBoundingClientRect().toJSON() as unknown);
    button.focus();
    await waitFor(() => expect(getComputedStyle(button).opacity).toBe('1'));
    await expect(getComputedStyle(time).visibility).toBe('hidden');
    await expect(parts.map((part) => part.getBoundingClientRect().toJSON() as unknown)).toEqual(
      before,
    );
    // Drawn 36 px tall inside the row, as every button (Q31).
    await expect(button.getBoundingClientRect().height).toBe(36);
    await expect(outside(row, [button])).toEqual([]);
    const { box } = hitBox(button);
    await expect(Math.round(box.height)).toBeGreaterThanOrEqual(MIN_HIT_PX);
    await expect(Math.round(box.width)).toBeGreaterThanOrEqual(MIN_HIT_PX);

    // Marked read: Idle now, and focus stays on its row.
    button.click();
    await waitFor(
      () => {
        const link = omegaRows(canvasElement)
          .find((found) => titleOf(found) === 'Rate-limit headers in the API docs')
          ?.querySelector('[data-test="session-row"]');
        return expect(document.activeElement).toBe(link);
      },
      { timeout: LOAD_MARGIN_MS },
    );
    await expectMasonrySettled(canvasElement, 'after marking read');
  },
};
