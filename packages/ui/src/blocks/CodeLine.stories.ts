import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { HIGHLIGHT_MARGIN_MS } from '../test-utils/layout';
import CodeLine from './CodeLine.vue';

/** One line of code, such as the command a permission asks to run. */
const meta = {
  title: 'Components/Blocks/CodeLine',
  component: CodeLine,
  args: { code: 'npm run migrate -- --env staging' },
  render: (args) => ({
    setup: () => () => h('div', { style: 'width: 340px' }, [h(CodeLine, args)]),
  }),
} satisfies Meta<typeof CodeLine>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Short: Story = {};

/** Too long for its line: cut off at the end, still one line. */
export const Long: Story = {
  args: {
    code: './gradlew assembleRelease --stacktrace --info -Pandroid.injected.signing.store.file=release.jks',
  },
  play: async ({ canvasElement }) => {
    const code = canvasElement.querySelector<HTMLElement>('[data-test="code-line"]')!;
    await expect(code.scrollWidth).toBeGreaterThan(code.clientWidth);
    const line = Number.parseFloat(getComputedStyle(code).lineHeight);
    await expect(code.clientHeight).toBeLessThan(line * 2);
  },
};

/** A Bash command highlighted (CNV-7), still one line and cut off at the end. */
export const Highlighted: Story = {
  args: {
    code: 'cargo clippy --workspace --all-targets --locked -- -D warnings 2>&1 | tee "clippy.log"',
    lang: 'bash',
  },
  play: async ({ canvasElement }) => {
    const code = canvasElement.querySelector<HTMLElement>('[data-test="code-line"]')!;
    await waitFor(() => expect(code).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    const coloured = [...code.querySelectorAll<HTMLElement>('span[style]')].filter((span) =>
      span.style.color.includes('--shiki-'),
    );
    await expect(coloured.length).toBeGreaterThan(0);
    const line = Number.parseFloat(getComputedStyle(code).lineHeight);
    await expect(code.clientHeight).toBeLessThan(line * 2);
  },
};
