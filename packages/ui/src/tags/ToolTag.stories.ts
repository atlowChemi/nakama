import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import ToolTag from './ToolTag.vue';

function tag(canvas: HTMLElement): HTMLElement {
  const found = canvas.querySelector<HTMLElement>('[data-test="tool-tag"]');
  if (!found) throw new Error('no tool tag');
  return found;
}

function shown(canvas: HTMLElement): string {
  return canvas.querySelector('[data-test="tool-tag-text"]')?.textContent ?? '';
}

/** The open tooltip's text, once one opens. */
async function tooltipText(): Promise<string> {
  let text = '';
  await waitFor(() => {
    text = document.querySelector('[data-test="tooltip"][data-open]')?.textContent ?? '';
    return expect(text).not.toBe('');
  });
  return text;
}

/**
 * The tool that reports a session, shown only when it is not Claude Code (SHL-D2): a filled tag at
 * the start of a row's meta line, so it never looks like the outlined worktree tag.
 */
const meta = {
  title: 'Components/Tags/ToolTag',
  component: ToolTag,
  args: { name: 'Cursor', description: null },
} satisfies Meta<typeof ToolTag>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Agent: Story = {
  play: async ({ canvasElement }) => {
    await expect(shown(canvasElement)).toBe('Cursor');
  },
};

export const BackgroundJob: Story = { args: { name: 'Background job' } };

/** A process Nakama did not recognize: the tooltip names it. */
export const UnknownTool: Story = {
  args: {
    name: 'Unknown tool',
    description: 'Reported by an unrecognized process named node. Not Claude Code.',
  },
  play: async ({ canvasElement }) => {
    await userEvent.hover(tag(canvasElement));
    await expect(await tooltipText()).toBe(
      'Unknown tool. Reported by an unrecognized process named node. Not Claude Code.',
    );
  },
};

/** Over 16 characters, the name is cut; the tooltip and screen readers get it whole. */
export const LongName: Story = {
  args: { name: 'Some Agent With A Long Name CLI' },
  play: async ({ canvasElement }) => {
    await expect(shown(canvasElement)).toBe('Some Agent With…');
    await userEvent.hover(tag(canvasElement));
    await expect(await tooltipText()).toBe('Some Agent With A Long Name CLI');
  },
};

/** Beside the outlined worktree tag and a meta line, as a row shows them. */
export const InAMetaLine: Story = {
  render: () => ({
    setup: () => () =>
      h('p', { style: 'display: flex; align-items: baseline; gap: 6px; font-size: 12px' }, [
        h(ToolTag, { name: 'Devin' }),
        h(
          'span',
          {
            style:
              'padding: 0 4px; border: 1px solid var(--color-border); border-radius: var(--radius-xs); font-family: var(--font-mono); font-size: 11px',
          },
          'feat-auth',
        ),
        h('span', { style: 'color: var(--color-subtle)' }, 'Bash · pnpm test auth'),
      ]),
  }),
  parameters: { controls: { disable: true } },
};
