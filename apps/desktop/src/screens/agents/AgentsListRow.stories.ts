import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import type { SessionSummary } from '../../bindings';
import { liveSessions } from '../../test-utils/backend';
import { NOW_MS, summary } from '../home/fixtures';
import AgentsListRow from './AgentsListRow.vue';
import { agentsFixture } from './fixtures';
import { type AgentRow, agentRow, agentRows } from './list';

/** The fixture's rows in list order, their times moved to the real now. */
function rows(sessions: readonly SessionSummary[] = agentsFixture()): AgentRow[] {
  return agentRows(liveSessions(sessions, NOW_MS), 'all');
}

function rowElements(canvas: HTMLElement): HTMLElement[] {
  return [...canvas.querySelectorAll<HTMLElement>('[data-test="agent-row"]')];
}

/** Rows in a list as narrow as the Agents column can be. */
function list(shown: readonly AgentRow[], selected: string | null, width = '300px') {
  return () =>
    h('ul', { style: { width, margin: 0, padding: 0, listStyle: 'none' } }, [
      shown.map((row) => h(AgentsListRow, { key: row.id, row, selected: row.id === selected })),
    ]);
}

/**
 * One session in the Agents list (CNV-2, the Agents board): status dot, title and time, the status
 * in its colour with project, tool (when not Claude Code) and launcher, and a one-line preview.
 * A link to the session's route; the selected row is highlighted and is the current page.
 */
const meta = {
  title: 'Screens/Agents/AgentsListRow',
  component: AgentsListRow,
  args: { row: rows()[0]!, selected: false },
  parameters: { appRouter: true },
  render: (args) => ({
    setup: () => () =>
      h('ul', { style: { width: '300px', margin: 0, padding: 0, listStyle: 'none' } }, [
        h(AgentsListRow, args),
      ]),
  }),
} satisfies Meta<typeof AgentsListRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every status the list shows, in its order: Needs you, Working, Unread (OpenCode), Idle, Ended. */
export const Statuses: Story = {
  render: () => ({ setup: () => list(rows(), null) }),
  play: async ({ canvasElement }) => {
    await expect(rowElements(canvasElement).map((row) => row.dataset['status'])).toEqual([
      'needs_you',
      'needs_you',
      'working',
      'working',
      'working',
      'unread',
      'idle',
      'idle',
      'idle',
      'ended',
    ]);
  },
};

/** The selected session: highlighted, and the current page for assistive technology. */
export const Selected: Story = {
  render: () => ({ setup: () => list(rows().slice(0, 3), 'claude-code:a-perm') }),
  play: async ({ canvasElement }) => {
    const current = rowElements(canvasElement).filter(
      (row) => row.getAttribute('aria-current') === 'page',
    );
    await expect(current.map((row) => row.textContent)).toEqual([
      expect.stringContaining('Hook helper'),
    ]);
  },
};

/**
 * Long text in a narrow column: the title, project and preview cut with an ellipsis, while the
 * time, status, tool and launcher keep their place inside the row.
 */
export const LongText: Story = {
  render: () => ({
    setup: () =>
      list(
        [
          agentRow(
            liveSessions(
              [
                summary('long', {
                  key: { source: 'opencode', id: 'long' },
                  tool: { kind: 'other_agent', name: 'A very long agent name indeed' },
                  launcher: { kind: 'other', name: 'Visual Studio Code' },
                  cwd: null,
                  start_cwd: null,
                  project_dir: '/Users/dev/work/an-unusually-long-project-folder-name',
                  title:
                    'Refactor the transcript parser so that every line type is recognised and counted',
                  last_message_preview:
                    'I split the parser into one function per line type and added a test for each.',
                }),
              ],
              NOW_MS,
            )[0]!,
          ),
        ],
        null,
        '280px',
      ),
  }),
  play: async ({ canvasElement }) => {
    const row = rowElements(canvasElement)[0]!;
    const box = row.getBoundingClientRect();
    for (const test of ['agent-row-time', 'agent-row-status', 'agent-row-launcher', 'tool-tag']) {
      const part = row.querySelector(`[data-test="${test}"]`)!.getBoundingClientRect();
      // oxlint-disable-next-line no-await-in-loop -- one part at a time
      await expect({
        test,
        inside: part.left >= box.left && part.right <= box.right + 0.5,
      }).toEqual({
        test,
        inside: true,
      });
    }
    for (const test of ['agent-row-title', 'agent-row-project', 'agent-row-preview']) {
      const part = row.querySelector<HTMLElement>(`[data-test="${test}"]`)!;
      // oxlint-disable-next-line no-await-in-loop -- one part at a time
      await expect({ test, cut: part.scrollWidth > part.clientWidth }).toEqual({ test, cut: true });
    }
  },
};
