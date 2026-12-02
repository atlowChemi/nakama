import { LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { Attention, SessionSummary } from '../../bindings';
import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { agoUs, fixture, folder, HOME, NOW_MS, summary } from './fixtures';
import NeedsSection from './NeedsSection.vue';

const NAMES = ['atlas', 'birch', 'cedar', 'delta', 'ember'];

/** Five sessions waiting, from 1 to 25 minutes, permissions and questions in turn. */
function manyWaits(): SessionSummary[] {
  return NAMES.map((name, index) => {
    const wait: Attention = {
      request:
        index % 2 === 0
          ? { type: 'permission', tool_name: 'Bash', summary: `pnpm --filter ${name} test` }
          : {
              type: 'question',
              origin: 'ask_user_question',
              question: `Ship ${name} now?`,
              options: [{ label: 'Yes' }, { label: 'Not yet' }],
              multi_select: false,
            },
      since: agoUs(60 * (1 + index * 6)),
      agent_id: null,
      mcp_server: null,
    };
    return summary(name, {
      ...folder(`${HOME}/work/${name}`),
      status: 'needs_you',
      status_since: wait.since,
      title: `Work on ${name}`,
      attention: wait,
      attentions: [wait],
    });
  });
}

function titles(canvas: HTMLElement): string[] {
  return [...canvas.querySelectorAll('[data-test="need-title"]')].map(
    (title) => title.textContent ?? '',
  );
}

/** Home's Needs you section (HOM-3): every wait, oldest first, in a wrapping grid. */
const meta = {
  title: 'Screens/Home/NeedsSection',
  component: NeedsSection,
  beforeEach: () => fakeBackend({ sessions: liveSessions(fixture(), NOW_MS) }),
} satisfies Meta<typeof NeedsSection>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Home fixture's two waits: the older question, then the permission. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(titles(canvasElement)).toEqual(['Stream review', 'Hook helper']), {
      timeout: LOAD_MARGIN_MS,
    });
  },
};

/** Five waits, oldest first in reading order, at full width and in a narrow window. */
export const Many: Story = {
  beforeEach: () => fakeBackend({ sessions: liveSessions(manyWaits(), NOW_MS).toReversed() }),
  play: async ({ canvasElement }) => {
    const oldestFirst = NAMES.map((name) => `Work on ${name}`).toReversed();
    await waitFor(() => expect(titles(canvasElement)).toEqual(oldestFirst), {
      timeout: LOAD_MARGIN_MS,
    });
    const list = canvasElement.querySelector<HTMLElement>('[data-test="needs-list"]');
    if (!list) throw new Error('no list');
    list.style.width = '320px';
    await expect(list.scrollWidth).toBeLessThanOrEqual(list.clientWidth);
    list.style.width = '';
  },
};

/** No session waits: the section says so. */
export const NothingNeedsYou: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(
        fixture().filter((session) => session.status !== 'needs_you'),
        NOW_MS,
      ),
    }),
  render: () => ({ setup: () => () => h(NeedsSection) }),
  play: async ({ canvasElement }) => {
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="needs-empty"]')).not.toBeNull(),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};
