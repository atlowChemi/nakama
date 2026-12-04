import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent } from 'storybook/test';
import { h, ref } from 'vue';

import Disclosure from './Disclosure.vue';

function toggle(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('button[aria-expanded]');
  if (!found) throw new Error('no toggle');
  return found;
}

/**
 * One line that expands to more: a real button with `aria-expanded`, so a click, Return or Space
 * opens and closes it. The parent keeps whether it is open (`v-model:expanded`).
 */
const meta = {
  title: 'Components/Conversation/Disclosure',
  component: Disclosure,
  args: { expanded: false },
  render: (args) => ({
    setup() {
      const expanded = ref(args.expanded);
      return () =>
        h('div', { style: { maxWidth: '520px' } }, [
          h(
            Disclosure,
            {
              ...args,
              expanded: expanded.value,
              'onUpdate:expanded': (value: boolean) => {
                expanded.value = value;
              },
            },
            {
              summary: () => 'Thinking',
              default: () => h('p', 'The user wants the tests to pass first, then the refactor.'),
            },
          ),
        ]);
    },
  }),
} satisfies Meta<typeof Disclosure>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Collapsed: only the line shows. */
export const Collapsed: Story = {
  play: async ({ canvasElement }) => {
    await expect(toggle(canvasElement)).toHaveAttribute('aria-expanded', 'false');
    await expect(canvasElement.textContent).not.toContain('tests to pass');
  },
};

/** Expanded: the body shows under the line, and the button controls it. */
export const Expanded: Story = {
  args: { expanded: true },
  play: async ({ canvasElement }) => {
    const button = toggle(canvasElement);
    await expect(button).toHaveAttribute('aria-expanded', 'true');
    const body = document.getElementById(button.getAttribute('aria-controls') ?? '');
    await expect(body?.textContent).toContain('tests to pass');
  },
};

/** The quiet variant, as thinking shows: a muted label, no frame. */
export const Quiet: Story = { args: { variant: 'quiet', expanded: true } };

/** By keyboard: Tab reaches the line, Return opens it, Space closes it. */
export const Keyboard: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.tab();
    await expect(document.activeElement).toBe(toggle(canvasElement));
    await userEvent.keyboard('{Enter}');
    await expect(toggle(canvasElement)).toHaveAttribute('aria-expanded', 'true');
    await expect(canvasElement.textContent).toContain('tests to pass');
    await userEvent.keyboard(' ');
    await expect(toggle(canvasElement)).toHaveAttribute('aria-expanded', 'false');
    await expect(canvasElement.textContent).not.toContain('tests to pass');
  },
};
