import { LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { agoUs, NOW_MS, summary } from '../home/fixtures';
import AgentsList from './AgentsList.vue';
import { agentsFixture, allReadFixture } from './fixtures';
import { ENDED_PAGE } from './list';
import { useAgentsList } from './useAgentsList';

function rowCount(canvas: HTMLElement): number {
  return canvas.querySelectorAll('[data-test="agent-row"]').length;
}

function chip(canvas: HTMLElement, id: string): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>(`[data-chip="${id}"]`);
  if (!found) throw new Error(`no ${id} chip`);
  return found;
}

/**
 * The Agents list column (CNV-2): heading with the live count, the filter chips with counts, and
 * one row per session, from a faked backend. No session is selected here; the screen's stories
 * select one through the route.
 */
const meta = {
  title: 'Screens/Agents/AgentsList',
  parameters: { appRouter: true },
  beforeEach: () => fakeBackend({ sessions: liveSessions(agentsFixture(), NOW_MS) }),
  render: () => ({
    setup() {
      const list = useAgentsList(null);
      return () => h('div', { style: { width: '320px' } }, [h(AgentsList, { list })]);
    },
  }),
} satisfies Meta;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every session under All; nine live, one ended. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(10), { timeout: LOAD_MARGIN_MS });
    await expect(canvasElement.querySelector('[data-test="agents-live"]')?.textContent).toBe(
      '9 live',
    );
  },
};

/** The Unread chip (PRD 08 FR-2a), between Working and Idle: the sessions with a message unseen. */
export const UnreadChip: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(10), { timeout: LOAD_MARGIN_MS });
    const labels = [...canvasElement.querySelectorAll('[data-test="filter-chip"]')].map((element) =>
      element.textContent?.replaceAll(/\s+/g, ' ').trim(),
    );
    await expect(labels).toEqual([
      'All 10',
      'Needs you 2',
      'Working 3',
      'Unread 1',
      'Idle 3',
      'Ended 1',
    ]);
    await userEvent.click(chip(canvasElement, 'unread'));
    await expect(rowCount(canvasElement)).toBe(1);
  },
};

/** Nothing unread: the Unread chip stays out of the row of chips. */
export const NothingUnread: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(allReadFixture(), NOW_MS),
    }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(10), { timeout: LOAD_MARGIN_MS });
    await expect(canvasElement.querySelector('[data-chip="unread"]')).toBeNull();
  },
};

/** A chip picked: only its rows, as many as it counts (PRD 08 AC-5). */
export const Filtered: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(10), { timeout: LOAD_MARGIN_MS });
    await userEvent.click(chip(canvasElement, 'working'));
    await expect(rowCount(canvasElement)).toBe(3);
    await expect(chip(canvasElement, 'working').textContent?.trim()).toBe('Working 3');
  },
};

/** Ended alone: the session that ended, kept until retention removes it (Q81). */
export const Ended: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(10), { timeout: LOAD_MARGIN_MS });
    await userEvent.click(chip(canvasElement, 'ended'));
    await expect(rowCount(canvasElement)).toBe(1);
    await expect(chip(canvasElement, 'ended').textContent?.trim()).toBe('Ended 1');
  },
};

/**
 * Many ended sessions: a page of them at first, then a page more with each press of the button,
 * which is drawn 36 px tall with a 44 px hit area.
 */
export const ShowMore: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(
        [
          summary('live', { status: 'working', title: 'Live one' }),
          ...Array.from({ length: ENDED_PAGE + 10 }, (_, index) =>
            summary(`e${index}`, {
              status: 'ended',
              status_since: agoUs(60 * (index + 1)),
              title: `Ended session ${index + 1}`,
            }),
          ),
        ],
        NOW_MS,
      ),
    }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(1 + ENDED_PAGE), {
      timeout: LOAD_MARGIN_MS,
    });
    const more = canvasElement.querySelector<HTMLButtonElement>('[data-test="agents-more"]')!;
    await expect(more.textContent?.trim()).toBe('Show 10 more ended');
    await expect(more.getBoundingClientRect().height).toBe(36);
    await userEvent.click(more);
    await expect(rowCount(canvasElement)).toBe(1 + ENDED_PAGE + 10);
    await expect(canvasElement.querySelector('[data-test="agents-more"]')).toBeNull();
  },
};

/** A chip with nothing under it. */
export const EmptyChip: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(
        agentsFixture().filter((s) => s.status !== 'needs_you'),
        NOW_MS,
      ),
    }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowCount(canvasElement)).toBe(8), { timeout: LOAD_MARGIN_MS });
    await userEvent.click(chip(canvasElement, 'needs_you'));
    await expect(canvasElement.querySelector('[data-test="agents-empty"]')?.textContent).toContain(
      'Nothing needs you',
    );
  },
};

/** No session yet. */
export const NoSessions: Story = {
  beforeEach: () => fakeBackend({ sessions: [] }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(canvasElement.querySelector('[data-test="agents-empty"]')?.textContent).toContain(
          'No sessions yet',
        ),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};

/** The sessions could not be read: the list says why, with no chips. */
export const ReadFailed: Story = {
  beforeEach: () => fakeBackend({ sessionsError: { kind: 'storage', message: 'disk I/O error' } }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(canvasElement.querySelector('[data-test="agents-error"]')?.textContent).toContain(
          'disk I/O error',
        ),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};
