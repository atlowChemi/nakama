import { eachFrame, LOAD_MARGIN_MS, outside, overlaps } from '@nakama/ui/test-utils/layout';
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
