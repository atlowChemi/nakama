import { contains, LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';
import { useRouter } from 'vue-router';

import { sessionPath } from '../../shell/router';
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
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      conversations: { 'claude-code:a-perm': conversationFixture() },
    }),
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
  beforeEach: () => fakeBackend({ sessions: liveSessions(manySessions(60), NOW_MS) }),
  render: screen({ height: '480px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    const side = part(canvasElement, 'agents-list');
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

/**
 * A wide window: the list, the conversation and the details rail side by side, as on the Agents
 * board, each scrolling apart.
 */
export const WithRail: Story = {
  args: { session: { source: 'claude-code', id: 'a-perm' } },
  render: screen({ height: '760px', width: '1240px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(part(canvasElement, 'details-rail')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    const list = part(canvasElement, 'agents-list').getBoundingClientRect();
    const header = part(canvasElement, 'conversation-header').getBoundingClientRect();
    const rail = part(canvasElement, 'details-rail').getBoundingClientRect();
    await expect(header.left).toBeGreaterThanOrEqual(list.right);
    await expect(rail.left).toBeGreaterThanOrEqual(header.right);
    await expect(Math.round(rail.top)).toBe(Math.round(list.top));
  },
};

/** A middle-sized main area: the rail goes under the conversation, beside the list. */
export const RailUnder: Story = {
  args: { session: { source: 'claude-code', id: 'a-perm' } },
  render: screen({ height: '760px', width: '900px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(part(canvasElement, 'details-rail')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    const list = part(canvasElement, 'agents-list').getBoundingClientRect();
    const header = part(canvasElement, 'conversation-header').getBoundingClientRect();
    const rail = part(canvasElement, 'details-rail').getBoundingClientRect();
    await expect(rail.left).toBeGreaterThanOrEqual(list.right - 1);
    await expect(rail.top).toBeGreaterThan(header.bottom);
    // The feed keeps its room beside the waits and the composer.
    await waitFor(() => expect(part(canvasElement, 'conversation-feed')).toBeTruthy(), {
      timeout: LOAD_MARGIN_MS,
    });
    const feed = part(canvasElement, 'conversation-feed').getBoundingClientRect();
    await expect(feed.height).toBeGreaterThanOrEqual(160);
    await expect(feed.bottom).toBeLessThanOrEqual(rail.top);
  },
};

/** A narrow main area (the sidebar expanded in a small window): the list stacks above. */
export const Narrow: Story = {
  args: { session: { source: 'claude-code', id: 'a-perm' } },
  render: screen({ width: '560px' }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(selectedRow(canvasElement)).not.toBeNull(), {
      timeout: LOAD_MARGIN_MS,
    });
    const list = part(canvasElement, 'agents-list').getBoundingClientRect();
    const conversation = part(canvasElement, 'conversation-title').getBoundingClientRect();
    await expect(conversation.top).toBeGreaterThanOrEqual(list.bottom);
    await expect(Math.round(list.width)).toBe(560);
  },
};
