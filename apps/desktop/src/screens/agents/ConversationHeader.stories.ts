import PanelToggle from '@nakama/ui/buttons/PanelToggle.vue';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h } from 'vue';

import { liveSessions } from '../../test-utils/backend';
import { NOW_MS } from '../home/fixtures';
import ConversationHeader from './ConversationHeader.vue';
import { agentsFixture } from './fixtures';
import { type AgentRow, agentRow } from './list';

/** The row of the fixture's session `id`, its times moved to the real now. */
function row(id: string): AgentRow {
  const found = liveSessions(agentsFixture(), NOW_MS).find((session) => session.key.id === id);
  if (!found) throw new Error(`no fixture session ${id}`);
  return agentRow(found);
}

function part(canvas: HTMLElement, test: string): HTMLElement | null {
  return canvas.querySelector<HTMLElement>(`[data-test="${test}"]`);
}

interface Args {
  readonly row: AgentRow;
  readonly mode?: string | null;
  readonly error?: string | null;
  readonly onMark?: () => unknown;
}

/** The header in a conversation `width` wide. */
function header(width: string) {
  return (args: Args) => ({
    setup: () => () =>
      h('div', { style: { width } }, [
        h(ConversationHeader, {
          row: args.row,
          mode: args.mode ?? null,
          error: args.error ?? null,
          onMark: () => {
            args.onMark?.();
          },
        }),
      ]),
  });
}

/**
 * The open conversation's header (CNV-6, PRD 08 FR-2a): the session's title, its project, the tool
 * when it is not Claude Code, and the app that launched it. While the session is Unread, the
 * Unread pill with its age and Mark as read.
 */
const meta = {
  title: 'Screens/Agents/ConversationHeader',
  args: { row: row('g-idle'), error: null, onMark: fn() },
  render: header('560px'),
} satisfies Meta<Args>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A Claude Code session that has nothing unread: title, project and launcher. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await expect(part(canvasElement, 'conversation-title')?.textContent?.trim()).not.toBe('');
    await expect(part(canvasElement, 'mark-read')).toBeNull();
  },
};

/** A Claude Desktop session waiting on the user, in auto mode, as on the Agents board. */
export const DesktopAuto: Story = {
  args: { row: row('a-perm'), mode: 'auto mode' },
  play: async ({ canvasElement }) => {
    await expect(part(canvasElement, 'conversation-mode')?.textContent).toContain('auto mode');
    await expect(part(canvasElement, 'conversation-status')?.textContent).toMatch(/^Needs you/);
  },
};

/** Another agent's session with a message unseen: its tool, the Unread pill, Mark as read. */
export const Unread: Story = {
  args: { row: row('o-unread') },
  play: async ({ args, canvasElement }) => {
    await expect(canvasElement.textContent).toContain('OpenCode');
    await expect(canvasElement.textContent).toContain('Unread');
    await userEvent.click(part(canvasElement, 'mark-read')!);
    await expect(args.onMark).toHaveBeenCalledOnce();
  },
};

/** Marking it read failed: the header says why, under Mark as read, which tries again. */
export const MarkFailed: Story = {
  args: {
    row: row('o-unread'),
    error: 'The session could not be marked read: database is locked',
  },
  play: async ({ canvasElement }) => {
    const error = part(canvasElement, 'mark-read-error');
    await expect(error?.getAttribute('role')).toBe('alert');
    await expect(error?.textContent?.trim()).toBe(
      'The session could not be marked read: database is locked',
    );
  },
};

/** A long title in a narrow conversation: cut on its one line rather than pushing the pill out. */
export const Narrow: Story = {
  args: {
    row: { ...row('o-unread'), title: 'Tidy the stories, then the fixtures, then the docs' },
  },
  render: header('320px'),
};

/**
 * CNV-7: one compact line with the panel toggles, the list's before the title and the details'
 * at the end; a long title and the facts after it are cut short to keep the line.
 */
export const WithToggles: Story = {
  args: {
    row: { ...row('a-perm'), title: 'Wire the hook helper to the socket server, then the docs' },
    mode: 'auto mode',
  },
  render: (args: Args) => ({
    setup: () => () =>
      h('div', { style: { width: '640px' } }, [
        h(
          ConversationHeader,
          { row: args.row, mode: args.mode ?? null, error: null },
          {
            start: () =>
              h(PanelToggle, {
                label: 'Hide session list',
                icon: 'sidebar',
                shown: true,
                keyshortcuts: 'Control+Meta+S',
                'data-test': 'list-toggle',
              }),
            end: () =>
              h(PanelToggle, {
                label: 'Show details',
                icon: 'details',
                shown: false,
                'data-test': 'rail-toggle',
              }),
          },
        ),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const line = part(canvasElement, 'conversation-header')!;
    const list = part(canvasElement, 'list-toggle')!.getBoundingClientRect();
    const rail = part(canvasElement, 'rail-toggle')!.getBoundingClientRect();
    const title = part(canvasElement, 'conversation-title')!.getBoundingClientRect();
    // One line: the toggles and the title share it.
    await expect(Math.abs(list.top - rail.top)).toBeLessThanOrEqual(1);
    await expect(title.left).toBeGreaterThanOrEqual(list.right);
    await expect(rail.right).toBeLessThanOrEqual(line.getBoundingClientRect().right);
    await expect(line.getBoundingClientRect().height).toBeLessThanOrEqual(57);
    const text = canvasElement.querySelector<HTMLElement>('.conversation-header-title-text')!;
    await expect(text.scrollWidth).toBeGreaterThan(text.clientWidth);
  },
};
