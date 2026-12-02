import {
  boxes,
  eachFrame,
  LOAD_MARGIN_MS,
  movedVertically,
  outside,
  overlaps,
} from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor, within } from 'storybook/test';
import { h } from 'vue';

import type { ConnectionStatus, InstallerError, SessionSummary } from '../bindings';
import { status } from '../screens/connect/fixtures';
import { fixture, NOW_MS, summary } from '../screens/home/fixtures';
import { type FakeBackend, fakeBackend, liveSessions } from '../test-utils/backend';
import AppShell from './AppShell.vue';
import { STORAGE_KEYS } from './storage';

/** Frames to watch the collapse for: longer than its transition (`--duration-base`, 200 ms). */
const TRANSITION_FRAMES = 30;

const BLOCKED: ConnectionStatus = {
  ...status('connected'),
  blocked: [
    {
      reason: 'disabled_by_policy',
      source: '~/.claude/settings.json',
      message: 'disableAllHooks is set in ~/.claude/settings.json',
    },
  ],
};

/** Connected, but Claude Code's new sessions send nothing (Q40). */
const NOT_REPORTING: ConnectionStatus = {
  ...status('connected'),
  reporting: {
    state: 'not_reporting',
    message: 'Claude Code sessions have run for minutes and sent nothing. Run /doctor to check.',
  },
};

const CHECK_FAILED: InstallerError = {
  kind: 'io',
  message: 'Could not read ~/.claude/settings.json',
  path: '~/.claude/settings.json',
};

/** `count` sessions that need you, for the badge's "99+". */
function waiting(count: number): SessionSummary[] {
  return Array.from({ length: count }, (_, index) =>
    summary(`wait-${index}`, { status: 'needs_you', title: `Waiting ${index + 1}` }),
  );
}

/**
 * The window's backend for a story, and whether the sidebar starts collapsed (the saved choice the
 * shell reads, as after a restart). Returns the cleanup.
 */
function windowState(backend: FakeBackend, collapsed = false): () => void {
  const stop = fakeBackend({ sessions: liveSessions(fixture(), NOW_MS), ...backend });
  localStorage.setItem(STORAGE_KEYS.sidebarCollapsed, String(collapsed));
  return () => {
    stop();
    localStorage.removeItem(STORAGE_KEYS.sidebarCollapsed);
    localStorage.removeItem(STORAGE_KEYS.lastScreen);
  };
}

/** The rows of the sidebar, top to bottom: what must never move when it collapses. */
function rows(sidebar: HTMLElement): HTMLElement[] {
  return [
    ...sidebar.querySelectorAll<HTMLElement>(
      '.brand, .nav-link, .sources-heading, [data-test="sources"] > li',
    ),
  ];
}

function sidebarOf(canvas: HTMLElement): HTMLElement {
  const sidebar = canvas.querySelector<HTMLElement>('[data-test="sidebar"]');
  if (!sidebar) throw new Error('no sidebar');
  return sidebar;
}

/** What may be wrong in one frame: rows overlapping, or the badge cut off by the sidebar. */
function frameProblems(sidebar: HTMLElement): string[] {
  const badge = sidebar.querySelector('[data-test="needs-you-badge"]');
  return [...overlaps(rows(sidebar)), ...(badge ? outside(sidebar, [badge]) : [])];
}

/**
 * The whole window (SHL-1, SHL-2): the real shell, its sidebar and Home, on a faked backend. The
 * sidebar's states come from the backend (the installer's status, the sessions) and from the saved
 * collapse choice, as in the app. Each story checks, in real WebKit, that collapsing and expanding
 * moves no sidebar row up or down in any frame of the animation, and never cuts off the Needs you
 * badge; hit areas are checked after every story (.storybook/preview.ts).
 */
const meta = {
  title: 'Shell/AppShell',
  component: AppShell,
  // The sidebar links through the app's routes (installed by apps/desktop/.storybook/preview.ts).
  parameters: { landmark: false, padded: false, appRouter: true },
  beforeEach: () => windowState({ status: status('connected') }),
  render: () => ({
    setup: () => () => h('div', { style: { height: '100vh' } }, [h(AppShell)]),
  }),
  play: async ({ canvasElement }) => {
    const sidebar = sidebarOf(canvasElement);
    // The footer shows the backend's answer, not "Checking…", unless the story never answers.
    await waitFor(() => expect(sidebar.querySelector('[data-test="sources"] li')).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(frameProblems(sidebar)).toEqual([]);

    const before = boxes(rows(sidebar));
    const toggle = within(sidebar).getByRole('button', { name: /sidebar/i });
    for (const pass of ['collapse', 'expand'] as const) {
      // oxlint-disable-next-line no-await-in-loop -- collapse, then back
      await userEvent.click(toggle);
      // oxlint-disable-next-line no-await-in-loop -- watch every frame of the animation
      const problems = await eachFrame(TRANSITION_FRAMES, () => [
        ...movedVertically(rows(sidebar), before),
        ...frameProblems(sidebar),
      ]);
      // oxlint-disable-next-line no-await-in-loop -- per pass, so a failure names the direction
      await expect({ pass, problems }).toEqual({ pass, problems: [] });
    }
  },
} satisfies Meta<typeof AppShell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Connected, with sessions that need you: Home's badge counts them. */
export const Connected: Story = {};

export const ConnectedCollapsed: Story = {
  beforeEach: () => windowState({ status: status('connected') }, true),
};

/** Nothing needs you: no badge, and Home's name is just "Home". */
export const NothingWaiting: Story = {
  beforeEach: () => windowState({ status: status('connected'), sessions: [] }),
};

/**
 * Home lists all 120 sessions as rows, the same controls Connected checks; measuring each one's hit
 * area would take about a minute on CI, so these two leave it to Connected.
 */
const MANY_ROWS = { hitAreas: false };

/** More than 99 waiting: the badge reads "99+" (the name has the exact count). */
export const ManyWaiting: Story = {
  parameters: MANY_ROWS,
  beforeEach: () => windowState({ status: status('connected'), sessions: waiting(120) }),
};

export const ManyWaitingCollapsed: Story = {
  parameters: MANY_ROWS,
  beforeEach: () => windowState({ status: status('connected'), sessions: waiting(120) }, true),
};

/** Nakama's hooks are out of date and the launch check could not repair them. */
export const NeedsAttention: Story = {
  beforeEach: () => windowState({ status: status('needs_repair') }),
};

export const NeedsAttentionCollapsed: Story = {
  beforeEach: () => windowState({ status: status('needs_repair') }, true),
};

export const NotConnected: Story = {
  beforeEach: () => windowState({ status: status('not_connected'), sessions: [] }),
};

export const NotConnectedCollapsed: Story = {
  beforeEach: () => windowState({ status: status('not_connected'), sessions: [] }, true),
};

/** A setting stops Claude Code from running hooks: this wins over every other state. */
export const HooksBlocked: Story = { beforeEach: () => windowState({ status: BLOCKED }) };

export const HooksBlockedCollapsed: Story = {
  beforeEach: () => windowState({ status: BLOCKED }, true),
};

/** Connected, but nothing reports: the line needs attention and has no link (Home says why). */
export const NotReporting: Story = { beforeEach: () => windowState({ status: NOT_REPORTING }) };

export const NotReportingCollapsed: Story = {
  beforeEach: () => windowState({ status: NOT_REPORTING }, true),
};

/** Before the first answer from the backend. */
export const Checking: Story = {
  beforeEach: () => windowState({ pending: ['installer_status'], sessions: [] }),
};

export const CheckingCollapsed: Story = {
  beforeEach: () => windowState({ pending: ['installer_status'], sessions: [] }, true),
};

export const CouldNotCheck: Story = {
  beforeEach: () => windowState({ statusError: CHECK_FAILED, sessions: [] }),
};

export const CouldNotCheckCollapsed: Story = {
  beforeEach: () => windowState({ statusError: CHECK_FAILED, sessions: [] }, true),
};
