import { LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { SessionSummary } from '../../bindings';
import { fakeBackend, liveSessions } from '../../test-utils/backend';
import { NOW_MS, summary } from '../home/fixtures';
import DetailsRail from './DetailsRail.vue';
import { agentsFixture } from './fixtures';
import { agentRow } from './list';

/** The fixture's session `id`, as it would be now. */
function session(id: string): SessionSummary {
  const found = liveSessions(agentsFixture(), NOW_MS).find((each) => each.key.id === id);
  if (!found) throw new Error(`no fixture session ${id}`);
  return found;
}

function rail(args: { session: SessionSummary }) {
  return {
    setup: () => () =>
      h('div', { style: { width: '280px' } }, [
        h(DetailsRail, { session: args.session, row: agentRow(args.session) }),
      ]),
  };
}

function value(canvas: HTMLElement, id: string): string {
  return canvas.querySelector(`dd[data-id="${id}"]`)?.textContent ?? '';
}

/**
 * The details rail (CNV-4, PRD 08 FR-10): the session's facts, the agent's plan with its progress,
 * the usage slot that USG-6 fills, and Reveal transcript in Finder.
 */
const meta = {
  title: 'Screens/Agents/DetailsRail',
  args: { session: session('a-perm') },
  beforeEach: () => fakeBackend({ sessions: liveSessions(agentsFixture(), NOW_MS) }),
  render: rail,
} satisfies Meta<{ session: SessionSummary }>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A Claude Desktop session two steps into its plan, as on the Agents board. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(value(canvasElement, 'directory')).toBe('~/work/alpha'), {
      timeout: LOAD_MARGIN_MS,
    });
    await expect(value(canvasElement, 'mode')).toBe('auto · high effort');
    await expect(value(canvasElement, 'process')).toBe('PID 17013 · alive');
    await expect(canvasElement.querySelector('[data-test="rail-plan"] h2')?.textContent).toBe(
      'Plan · step 2 of 4',
    );
    await userEvent.click(canvasElement.querySelector('[data-test="reveal-transcript"]')!);
    await expect(canvasElement.querySelector('[data-test="reveal-error"]')).toBeNull();
  },
};

/** No plan shared, no transcript, and facts the agent never reported. */
export const Sparse: Story = {
  args: { session: summary('bare', { title: 'Bare session' }) },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('[data-test="rail-no-plan"]')).not.toBeNull();
    const button = canvasElement.querySelector('[data-test="reveal-transcript"]')!;
    await expect(button.getAttribute('aria-disabled')).toBe('true');
    await expect(value(canvasElement, 'mode')).toBe('Not reported');
  },
};

/** An ended session whose process exited. */
export const Exited: Story = {
  args: {
    session: {
      ...session('a-perm'),
      status: 'ended',
      attention: null,
      attentions: [],
      end_reason: 'process_exited',
      process: { pid: 17_013, liveness: 'exited' },
    },
  },
  play: async ({ canvasElement }) => {
    await expect(value(canvasElement, 'process')).toBe('PID 17013 · exited');
    await expect(value(canvasElement, 'state')).toMatch(/^Ended/);
  },
};

/** The transcript file is gone: the rail says so under the button. */
export const RevealFailed: Story = {
  beforeEach: () =>
    fakeBackend({
      sessions: liveSessions(agentsFixture(), NOW_MS),
      revealError: { kind: 'missing', path: '/Users/dev/.claude/projects/alpha/a-perm.jsonl' },
    }),
  play: async ({ canvasElement }) => {
    await userEvent.click(canvasElement.querySelector('[data-test="reveal-transcript"]')!);
    await waitFor(
      () =>
        expect(canvasElement.querySelector('[data-test="reveal-error"]')?.textContent?.trim()).toBe(
          'The transcript file is not there any more.',
        ),
      { timeout: LOAD_MARGIN_MS },
    );
  },
};
