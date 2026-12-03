import { contains, LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { NOW_MS } from '../home/fixtures';
import AgentsScreen from './AgentsScreen.vue';
import { agentsFixture, manySessions } from './fixtures';

function selectedRow(canvas: HTMLElement): HTMLElement | null {
  return canvas.querySelector<HTMLElement>('[data-test="agent-row"][aria-current="page"]');
}

function part(canvas: HTMLElement, test: string): HTMLElement {
  const found = canvas.querySelector<HTMLElement>(`[data-test="${test}"]`);
  if (!found) throw new Error(`no ${test}`);
  return found;
}

/**
 * The Agents screen (CNV-2): the session list beside the conversation area, which says what is
 * coming until the conversation view (CNV-3) is built. The route selects a session (PRD 08 FR-2);
 * here the story passes the route's session as the screen's prop.
 */
const meta = {
  title: 'Screens/Agents',
  component: AgentsScreen,
  args: { session: null },
  parameters: { appRouter: true, padded: false },
  beforeEach: () => fakeBackend({ sessions: liveSessions(agentsFixture(), NOW_MS) }),
  render: (args) => ({
    setup: () => () => h('div', { style: { height: '760px' } }, [h(AgentsScreen, args)]),
  }),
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
  render: (args) => ({
    setup: () => () => h('div', { style: { height: '480px' } }, [h(AgentsScreen, args)]),
  }),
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

/** A narrow main area (the sidebar expanded in a small window): the list stacks above. */
export const Narrow: Story = {
  args: { session: { source: 'claude-code', id: 'a-perm' } },
  render: (args) => ({
    setup: () => () => h('div', { style: { width: '560px' } }, [h(AgentsScreen, args)]),
  }),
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
