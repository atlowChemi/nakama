import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, within } from 'storybook/test';
import { h, ref } from 'vue';

import type { ConnectionStatus, InstallerError } from '../bindings';
import { status } from '../screens/connect/fixtures';
import {
  boxes,
  eachFrame,
  movedVertically,
  outside,
  overlaps,
  smallHitAreas,
} from '../test-utils/layout';
import AppSidebar from './AppSidebar.vue';
import { sourceLines } from './sidebar';

/** Frames to watch the collapse for: longer than its transition (`--duration-base`). */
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

const CHECK_FAILED: InstallerError = {
  kind: 'io',
  message: 'Could not read ~/.claude/settings.json',
  path: '~/.claude/settings.json',
};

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
 * The sidebar (SHL-1, SHL-2) beside an empty main area, as the shell lays it out. Its toggle works,
 * so a story can be collapsed and expanded by hand. Each story checks, in real WebKit:
 * - every control has a hit area of at least 44 px both ways (Q31);
 * - collapsing and expanding moves no row up or down, in any frame of the animation, and the Needs
 *   you badge is never cut off.
 */
const meta = {
  title: 'Shell/AppSidebar',
  component: AppSidebar,
  args: {
    collapsed: false,
    needsYou: 3,
    sources: sourceLines(status('connected'), null),
  },
  parameters: { landmark: false, padded: false },
  render: (args) => ({
    setup() {
      const collapsed = ref(args.collapsed);
      return () =>
        h('div', { class: 'sb-shell' }, [
          h(AppSidebar, {
            ...args,
            collapsed: collapsed.value,
            onToggle: () => {
              collapsed.value = !collapsed.value;
            },
          }),
          h('main', { class: 'sb-shell-main' }, [h('h1', 'Home')]),
        ]);
    },
  }),
  play: async ({ canvasElement }) => {
    const sidebar = sidebarOf(canvasElement);
    await expect(smallHitAreas(sidebar)).toEqual([]);
    await expect(frameProblems(sidebar)).toEqual([]);

    const before = boxes(rows(sidebar));
    const toggle = within(sidebar).getByRole('button', { name: /sidebar/i });
    for (let pass = 0; pass < 2; pass += 1) {
      // oxlint-disable-next-line no-await-in-loop -- collapse, then expand back
      await userEvent.click(toggle);
      // oxlint-disable-next-line no-await-in-loop -- watch every frame of the animation
      const problems = await eachFrame(TRANSITION_FRAMES, () => [
        ...movedVertically(rows(sidebar), before),
        ...frameProblems(sidebar),
      ]);
      // oxlint-disable-next-line no-await-in-loop -- per pass, so a failure names the direction
      await expect({ pass: pass === 0 ? 'collapse' : 'expand', problems }).toEqual({
        pass: pass === 0 ? 'collapse' : 'expand',
        problems: [],
      });
    }
    await expect(smallHitAreas(sidebar)).toEqual([]);
  },
} satisfies Meta<typeof AppSidebar>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Connected: Story = {};

export const ConnectedCollapsed: Story = { args: { collapsed: true } };

/** Nothing needs you: no badge, and Home's name is just "Home". */
export const NothingWaiting: Story = { args: { needsYou: 0 } };

/** More than 99 waiting: the badge reads "99+" (the name has the exact count). */
export const ManyWaiting: Story = { args: { needsYou: 120 } };

export const ManyWaitingCollapsed: Story = { args: { needsYou: 120, collapsed: true } };

export const NeedsAttention: Story = {
  args: { sources: sourceLines(status('needs_repair'), null) },
};

export const NeedsAttentionCollapsed: Story = {
  args: { sources: sourceLines(status('needs_repair'), null), collapsed: true },
};

export const NotConnected: Story = {
  args: { needsYou: 0, sources: sourceLines(status('not_connected'), null) },
};

export const NotConnectedCollapsed: Story = {
  args: { needsYou: 0, sources: sourceLines(status('not_connected'), null), collapsed: true },
};

/** A setting stops Claude Code from running hooks: this wins over every other state. */
export const HooksBlocked: Story = { args: { sources: sourceLines(BLOCKED, null) } };

export const HooksBlockedCollapsed: Story = {
  args: { sources: sourceLines(BLOCKED, null), collapsed: true },
};

/** Before the first answer from the backend. */
export const Checking: Story = { args: { needsYou: 0, sources: sourceLines(null, null) } };

export const CheckingCollapsed: Story = {
  args: { needsYou: 0, sources: sourceLines(null, null), collapsed: true },
};

export const CouldNotCheck: Story = {
  args: { needsYou: 0, sources: sourceLines(null, CHECK_FAILED) },
};

export const CouldNotCheckCollapsed: Story = {
  args: { needsYou: 0, sources: sourceLines(null, CHECK_FAILED), collapsed: true },
};
