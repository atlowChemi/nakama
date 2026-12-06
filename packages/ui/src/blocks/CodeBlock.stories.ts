import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { HIGHLIGHT_MARGIN_MS } from '../test-utils/layout';
import CodeBlock from './CodeBlock.vue';

const LONG = Array.from(
  { length: 20 },
  (_, line) => `echo "step ${line + 1}" && ./scripts/run-step --verbose ${line + 1}`,
).join('\n');

function block(canvas: HTMLElement): HTMLElement {
  const found = canvas.querySelector<HTMLElement>('pre');
  if (!found) throw new Error('no code block');
  return found;
}

/**
 * Code shown in full, such as the command an agent wants to run: it wraps to its width and never
 * scrolls sideways; past eight lines it scrolls down, and only then takes keyboard focus.
 */
const meta = {
  title: 'Components/Blocks/CodeBlock',
  component: CodeBlock,
  args: { code: 'cargo test -p nakama-core' },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '360px' } }, [h(CodeBlock, args)]),
  }),
} satisfies Meta<typeof CodeBlock>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One short line: not focusable, nothing to scroll. */
export const Short: Story = {
  play: async ({ canvasElement }) => {
    await expect(block(canvasElement)).not.toHaveAttribute('tabindex');
  },
};

/** A long unbroken line wraps instead of scrolling sideways. */
export const LongLine: Story = {
  args: { code: `curl https://example.com/${'a'.repeat(160)}` },
  play: async ({ canvasElement }) => {
    const pre = block(canvasElement);
    await expect(pre.scrollWidth).toBeLessThanOrEqual(pre.clientWidth);
    await expect(pre).not.toHaveAttribute('tabindex');
  },
};

/** Twenty lines: it scrolls down and is focusable, so the keyboard can scroll it too. */
export const ManyLines: Story = {
  args: { code: LONG },
  play: async ({ canvasElement }) => {
    const pre = block(canvasElement);
    await waitFor(() => expect(pre).toHaveAttribute('tabindex', '0'));
    await expect(pre.scrollHeight).toBeGreaterThan(pre.clientHeight);
  },
};

/**
 * A Bash command highlighted (CNV-7): coloured with the code tokens once Shiki has loaded, on the
 * code background; the text is unchanged.
 */
export const Highlighted: Story = {
  args: {
    code: 'git -C ~/work/alpha log --oneline -n 5 | grep "fix" && echo $HOME # recent fixes',
    lang: 'bash',
  },
  play: async ({ canvasElement }) => {
    const pre = block(canvasElement);
    await waitFor(() => expect(pre).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    const coloured = [...pre.querySelectorAll<HTMLElement>('span[style]')].filter((span) =>
      span.style.color.includes('--shiki-'),
    );
    await expect(coloured.length).toBeGreaterThan(0);
    await expect(pre.textContent).toBe(
      'git -C ~/work/alpha log --oneline -n 5 | grep "fix" && echo $HOME # recent fixes',
    );
  },
};
