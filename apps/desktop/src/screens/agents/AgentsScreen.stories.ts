import { contains, LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';
import { useRouter } from 'vue-router';

import { sessionPath } from '../../shell/router';
import { STORAGE_KEYS } from '../../shell/storage';
import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { NOW_MS } from '../home/fixtures';
import AgentsScreen from './AgentsScreen.vue';
import { conversationFixture } from './conversationFixtures';
import { agentsFixture, manySessions } from './fixtures';
import type { RoutedSession } from './list';

/**
 * The screen in a box of `style`, on the route of the session it selects, as the app shows it
 * (each row's link says whether it is the current page from the route).
 */
function screen(style: Record<string, string>) {
  return (args: { session?: RoutedSession | null }) => ({
    setup() {
      const router = useRouter();
      const { session } = args;
      void router.push(session ? sessionPath(session.source, session.id) : '/agents');
      return () => h('div', { style }, [h(AgentsScreen, args)]);
    },
  });
}

function selectedRow(canvas: HTMLElement): HTMLElement | null {
  return canvas.querySelector<HTMLElement>('[data-test="agent-row"][aria-current="page"]');
}

/** Sets the remembered panels (CNV-7): the list hidden, the rail closed; else their defaults. */
function remember(panels: { listHidden?: boolean; railClosed?: boolean } = {}): void {
  try {
    localStorage.setItem(STORAGE_KEYS.agentsListHidden, String(panels.listHidden ?? false));
    localStorage.setItem(STORAGE_KEYS.agentsRailOpen, String(!(panels.railClosed ?? false)));
  } catch {
    // Without storage the screen uses its defaults, which these stories expect anyway.
  }
}

function part(canvas: HTMLElement, test: string): HTMLElement {
  const found = canvas.querySelector<HTMLElement>(`[data-test="${test}"]`);
  if (!found) throw new Error(`no ${test}`);
  return found;
}

/**
 * The Agents screen (PRD 08): the session list beside the open session's conversation and its
 * details rail. The route selects a session (PRD 08 FR-2); here the story goes to that route and
 * passes its session as the screen's prop.
 */
const meta = {
  title: 'Screens/Agents',
  component: AgentsScreen,
  args: { session: null },
  parameters: { appRouter: true, padded: false },
  beforeEach: () => {
    remember();
    return fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      conversations: { 'claude-code:a-perm': conversationFixture() },
    });
  },
  render: screen({ height: '760px' }),
} satisfies Meta<typeof AgentsScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Nothing selected: the list, and a prompt to pick a session. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(part(canvasElement, 'agent-rows')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(selectedRow(canvasElement)).toBeNull();
    await expect(part(canvasElement, 'conversation-pane').textContent).toContain('Pick a session');
  },
};

/** A session selected by its route: its row is highlighted and its title heads the conversation. */
export const Selected: Story = {
  args: { session: { source: 'claude-code', id: 'a-perm' } },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(selectedRow(canvasElement)?.textContent).toContain('Hook helper');
    await expect(part(canvasElement, 'conversation-title').textContent?.trim()).toBe('Hook helper');
    // Its conversation reads under the header.
    await waitFor(() => expect(part(canvasElement, 'conversation-feed')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
  },
};

/**
 * An Unread session open while marking it read has not answered yet: the header shows the tool
 * (not Claude Code), the launcher, the Unread pill with its age, and Mark as read (SHL-D2 board).
 * Once marked, both go.
 */
export const UnreadOpen: Story = {
  args: { session: { source: 'opencode', id: 'o-unread' } },
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      pending: ['mark_session_read'],
    }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(part(canvasElement, 'mark-read')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    const header = part(canvasElement, 'conversation-header');
    await expect(header.textContent).toContain('OpenCode');
    await expect(part(canvasElement, 'conversation-status').textContent).toMatch(/^Unread/);
  },
};

/** Opening an Unread session marks it read: the header has no Unread pill or Mark as read. */
export const UnreadMarkedOnOpen: Story = {
  args: { session: { source: 'opencode', id: 'o-unread' } },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)?.dataset['status']).toBe('idle'), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(canvasElement.querySelector('[data-test="mark-read"]')).toBeNull();
  },
};

/** The route names a session Nakama does not have (deleted after it ended, or ignored). */
export const Missing: Story = {
  args: { session: { source: 'claude-code', id: 'gone' } },
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(part(canvasElement, 'conversation-pane').textContent).toContain(
          'Nakama has no such session',
        ),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/**
 * A deep link to a row far down a long list (from Home, a notification or the popover): the list
 * scrolls just enough to show it.
 */
export const DeepLink: Story = {
  args: { session: { source: 'claude-code', id: 'many-59' } },
  beforeEach: () => {
    remember();
    return fakeBackend({ sessions: liveSessions(manySessions(60), NOW_MS) });
  },
  render: screen({ height: '480px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    const side = part(canvasElement, 'agents-side');
    await waitFor(
      () =>
        expect(
          contains(
            side.getBoundingClientRect(),
            selectedRow(canvasElement)!.getBoundingClientRect(),
          ),
        ).toBe(true),
      { timeout: LOAD_MARGIN_MS },
    );
    await expect(side.scrollTop).toBeGreaterThan(0);
  },
};

const OPEN = { source: 'claude-code', id: 'a-perm' } as const;

/** Waits for the open conversation's feed, and returns the screen's parts' boxes. */
async function opened(canvas: HTMLElement) {
  await waitFor(() => expect(part(canvas, 'conversation-feed')).toBeTruthy(), {
    timeout: LOAD_MARGIN_MS,
  });
  const box = (test: string) =>
    canvas.querySelector(`[data-test="${test}"]`)?.getBoundingClientRect() ?? null;
  /** The rail's panel, its border included. */
  const rail = () =>
    canvas.querySelector('[data-agents-part="rail"]')?.getBoundingClientRect() ?? null;
  return {
    screen: box('agents-screen')!,
    header: box('conversation-header')!,
    feed: box('conversation-feed')!,
    composer: box('session-composer'),
    list: canvas.querySelector<HTMLElement>('[data-test="agents-side"]')!,
    rail,
  };
}

/**
 * The rail is never under the conversation: it shares the conversation's rows (beside it, or over
 * its end), starting under the header.
 */
async function notUnder(canvas: HTMLElement): Promise<void> {
  const rail = canvas.querySelector('[data-agents-part="rail"]')!.getBoundingClientRect();
  const conversation = part(canvas, 'agents-conversation').getBoundingClientRect();
  const header = part(canvas, 'conversation-header').getBoundingClientRect();
  await expect(rail.top).toBeGreaterThanOrEqual(header.bottom - 0.5);
  await expect(rail.top).toBeLessThan(conversation.bottom);
  await expect(Math.round(rail.bottom)).toBe(Math.round(conversation.bottom));
  await expect(rail.left).toBeGreaterThan(conversation.left);
}

function railPlace(canvas: HTMLElement): string | undefined {
  return canvas.querySelector<HTMLElement>('.agents')?.dataset['rail'];
}

/** The items' column in the feed: centred, at most 760 px plus its gutters. */
function column(canvas: HTMLElement): DOMRect {
  const list = canvas.querySelector('[data-test="conversation-feed"] ol');
  if (!list) throw new Error('no feed list');
  return list.getBoundingClientRect();
}

/**
 * CNV-7 on a wide window (1,440 points): the list, the conversation and the details rail side by
 * side under one header line. The conversation runs the full height, its items in a centred column
 * about 760 points wide, the composer at the bottom; the rail is a column beside it, never under.
 */
export const Wide: Story = {
  args: { session: OPEN },
  render: screen({ height: '760px', width: '1440px' }),
  play: async ({ canvasElement }) => {
    const parts = await opened(canvasElement);
    await expect(railPlace(canvasElement)).toBe('beside');
    const rail = parts.rail()!;
    const list = parts.list.getBoundingClientRect();
    await expect(Math.round(list.width)).toBe(264);
    await expect(parts.header.left).toBeGreaterThanOrEqual(list.right - 0.5);
    // The header spans the conversation and the rail; both start under it.
    await expect(Math.round(parts.header.right)).toBe(Math.round(parts.screen.right));
    await expect(rail.top).toBeGreaterThanOrEqual(parts.header.bottom - 0.5);
    await expect(Math.round(rail.width)).toBe(300);
    await expect(rail.left).toBeGreaterThanOrEqual(parts.feed.right - 0.5);
    await expect(Math.round(rail.bottom)).toBe(Math.round(parts.screen.bottom));
    await notUnder(canvasElement);
    // The items' column, centred in the feed.
    const items = column(canvasElement);
    await expect(items.width).toBeLessThanOrEqual(808.5);
    await expect(
      Math.abs(items.left - parts.feed.left - (parts.feed.right - items.right)),
    ).toBeLessThanOrEqual(1);
    // The composer is pinned at the bottom, in the same column.
    if (parts.composer) {
      await expect(parts.composer.top).toBeGreaterThanOrEqual(parts.feed.bottom);
      await expect(Math.abs(parts.composer.left - items.left)).toBeLessThanOrEqual(1);
    }
  },
};

/** The rail closed on a wide window, as remembered: the conversation takes its room. */
export const WideRailClosed: Story = {
  args: { session: OPEN },
  beforeEach: () => {
    remember({ railClosed: true });
    return fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      conversations: { 'claude-code:a-perm': conversationFixture() },
    });
  },
  render: screen({ height: '760px', width: '1440px' }),
  play: async ({ canvasElement }) => {
    const parts = await opened(canvasElement);
    await expect(railPlace(canvasElement)).toBe('closed');
    await expect(parts.rail()).toBeNull();
    await expect(Math.round(parts.feed.right)).toBe(Math.round(parts.screen.right));
    const toggle = part(canvasElement, 'rail-toggle');
    await expect(toggle).toHaveAccessibleName('Show details');
    await expect(toggle).not.toHaveAttribute('aria-controls');
    // Opened again, it is remembered.
    await userEvent.click(toggle);
    await waitFor(() => expect(parts.rail()).not.toBeNull());
    await expect(toggle).toHaveAccessibleName('Hide details');
    await expect(localStorage.getItem(STORAGE_KEYS.agentsRailOpen)).toBe('true');
  },
};

/** The session list hidden beside the conversation, as remembered: the header starts at the edge. */
export const WideListHidden: Story = {
  args: { session: OPEN },
  beforeEach: () => {
    remember({ listHidden: true });
    return fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      conversations: { 'claude-code:a-perm': conversationFixture() },
    });
  },
  render: screen({ height: '760px', width: '1440px' }),
  play: async ({ canvasElement }) => {
    const parts = await opened(canvasElement);
    await expect(parts.list).not.toBeVisible();
    await expect(Math.round(parts.header.left)).toBe(Math.round(parts.screen.left));
    await expect(part(canvasElement, 'list-toggle')).toHaveAccessibleName('Show session list');
    await expect(railPlace(canvasElement)).toBe('beside');
  },
};

/**
 * A narrow window (1,000 points): the rail starts closed and opens over the conversation, under
 * the header, leaving the conversation's width as it was. Focus moves into it; Escape closes it and
 * hands focus back to its toggle.
 */
export const NarrowRailOver: Story = {
  args: { session: OPEN },
  render: screen({ height: '760px', width: '1000px' }),
  play: async ({ canvasElement }) => {
    const parts = await opened(canvasElement);
    await expect(railPlace(canvasElement)).toBe('closed');
    const toggle = part(canvasElement, 'rail-toggle');
    await expect(toggle).toHaveAccessibleName('Show details');
    await userEvent.click(toggle);
    await waitFor(() => expect(railPlace(canvasElement)).toBe('over'));
    const rail = parts.rail()!;
    const feed = part(canvasElement, 'conversation-feed').getBoundingClientRect();
    await expect(Math.round(feed.width)).toBe(Math.round(parts.feed.width));
    await expect(rail.top).toBeGreaterThanOrEqual(parts.header.bottom - 0.5);
    await expect(Math.round(rail.right)).toBe(Math.round(parts.screen.right));
    await expect(rail.left).toBeGreaterThan(feed.left);
    await notUnder(canvasElement);
    const panel = canvasElement.querySelector('[data-agents-part="rail"]');
    await waitFor(() => expect(panel).toHaveFocus());
    // What the rail covers is inert: the browser keeps focus out of it (Tab, Shift+Tab, a click),
    // so focusing the composer under the rail leaves focus in the rail.
    await expect(part(canvasElement, 'agents-conversation')).toHaveAttribute('inert');
    part(canvasElement, 'composer-field').focus();
    await expect(panel).toHaveFocus();
    // Opening it over the conversation is not remembered.
    await expect(localStorage.getItem(STORAGE_KEYS.agentsRailOpen)).toBe('true');
    // The pointer leaves the toggle: an open tooltip takes the first Escape (WCAG 1.4.13).
    await userEvent.unhover(toggle);
    await waitFor(() =>
      expect(document.querySelector('[data-test="tooltip"][data-open]')).toBeNull(),
    );
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(railPlace(canvasElement)).toBe('closed'));
    await expect(toggle).toHaveFocus();
  },
};

/** The rail open over the conversation on a narrow window, for the layout and contrast checks. */
export const NarrowRailOpen: Story = {
  args: { session: OPEN },
  parameters: {
    // The rail lies over the conversation on purpose, which is inert under it until Escape or the
    // toggle closes it, so the hit-area check would count its controls as too small.
    // NarrowRailOver checks the same screen with the rail closed again.
    hitAreas: false,
  },
  render: screen({ height: '760px', width: '1000px' }),
  play: async ({ canvasElement }) => {
    await opened(canvasElement);
    await userEvent.click(part(canvasElement, 'rail-toggle'));
    await waitFor(() => expect(railPlace(canvasElement)).toBe('over'));
  },
};

/**
 * The list hidden on a narrow window with ⌃⌘S, focus in it: focus moves to the list's toggle, and
 * the conversation takes the room. ⌃⌘S shows it again.
 */
export const NarrowListShortcut: Story = {
  args: { session: OPEN },
  render: screen({ height: '760px', width: '1000px' }),
  play: async ({ canvasElement }) => {
    const parts = await opened(canvasElement);
    const toggle = part(canvasElement, 'list-toggle');
    await expect(toggle).toHaveAttribute('aria-keyshortcuts', 'Control+Meta+S');
    await expect(toggle).toHaveAccessibleName('Hide session list');
    selectedRow(canvasElement)!.focus();
    await userEvent.keyboard('{Control>}{Meta>}s{/Meta}{/Control}');
    await waitFor(() => expect(parts.list).not.toBeVisible());
    await expect(toggle).toHaveFocus();
    await expect(toggle).toHaveAccessibleName('Show session list');
    const header = part(canvasElement, 'conversation-header').getBoundingClientRect();
    await expect(Math.round(header.left)).toBe(Math.round(parts.screen.left));
    await expect(localStorage.getItem(STORAGE_KEYS.agentsListHidden)).toBe('true');
    await userEvent.keyboard('{Control>}{Meta>}s{/Meta}{/Control}');
    await waitFor(() => expect(parts.list).toBeVisible());
  },
};

/** A very narrow main area (the sidebar expanded in a small window): the list stacks above. */
export const Stacked: Story = {
  args: { session: OPEN },
  render: screen({ width: '560px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    const list = part(canvasElement, 'agents-list').getBoundingClientRect();
    const conversation = part(canvasElement, 'conversation-title').getBoundingClientRect();
    await expect(conversation.top).toBeGreaterThanOrEqual(list.bottom);
    await expect(Math.round(list.width)).toBe(560);
    // The rail never stacks under the conversation: it starts closed, and opens over it.
    await expect(railPlace(canvasElement)).toBe('closed');
    await waitFor(() => expect(part(canvasElement, 'conversation-feed')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    await userEvent.click(part(canvasElement, 'rail-toggle'));
    await waitFor(() => expect(railPlace(canvasElement)).toBe('over'));
    await notUnder(canvasElement);
    // Closed again for the hit-area check: under the rail, the conversation is inert on purpose.
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-agents-part="rail"]')).toHaveFocus(),
    );
    await userEvent.unhover(part(canvasElement, 'rail-toggle'));
    await waitFor(() =>
      expect(document.querySelector('[data-test="tooltip"][data-open]')).toBeNull(),
    );
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(railPlace(canvasElement)).toBe('closed'));
  },
};

/**
 * The window narrows with focus in the rail beside the conversation: the rail closes (it would lie
 * over the conversation, which starts closed) and focus moves to its toggle, not to the page.
 */
export const ResizeWithFocusInRail: Story = {
  args: { session: OPEN },
  render: screen({ height: '760px', width: '1440px' }),
  play: async ({ canvasElement }) => {
    await opened(canvasElement);
    await expect(railPlace(canvasElement)).toBe('beside');
    canvasElement.querySelector<HTMLElement>('[data-test="reveal-transcript"]')!.focus();
    part(canvasElement, 'agents-screen').parentElement!.style.width = '1000px';
    await waitFor(() => expect(railPlace(canvasElement)).toBe('closed'));
    await waitFor(() => expect(part(canvasElement, 'rail-toggle')).toHaveFocus());
  },
};
