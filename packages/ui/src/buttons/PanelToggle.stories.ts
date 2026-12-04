import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h, ref } from 'vue';

import PanelToggle from './PanelToggle.vue';

function button(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('button.panel-toggle');
  if (!found) throw new Error('no panel toggle');
  return found;
}

/** Its accessible name: the tooltip it points to with aria-labelledby. */
function nameOf(element: HTMLElement): string {
  const id = element.getAttribute('aria-labelledby');
  return id ? (element.ownerDocument.getElementById(id)?.textContent ?? '') : '';
}

/**
 * Shows or hides a panel of a screen (CNV-7): the Agents screen's session list (a panel at the
 * start) and its details rail (at the end). An icon button named by its tooltip with what it does;
 * the icon is in the full text colour while the panel shows.
 */
const meta = {
  title: 'Components/Buttons/PanelToggle',
  component: PanelToggle,
  args: {
    label: 'Hide details',
    icon: 'details',
    shown: true,
    controls: 'story-panel',
    onToggle: fn(),
  },
  render: (args) => ({
    setup: () => () =>
      h('div', [
        h(PanelToggle, args),
        h('p', { id: 'story-panel', hidden: !args.shown }, 'The panel'),
      ]),
  }),
} satisfies Meta<typeof PanelToggle>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The details rail shows: the toggle hides it, and points at it. */
export const DetailsShown: Story = {
  play: async ({ canvasElement, args }) => {
    const toggle = button(canvasElement);
    await expect(nameOf(toggle)).toBe('Hide details');
    await expect(toggle).toHaveAttribute('aria-controls', 'story-panel');
    const { width, height } = toggle.getBoundingClientRect();
    await expect([width, height]).toEqual([36, 36]);
    await userEvent.click(toggle);
    await expect(args.onToggle).toHaveBeenCalledOnce();
  },
};

/** The rail is closed: the toggle shows it, quieter, and points at nothing. */
export const DetailsHidden: Story = {
  args: { label: 'Show details', shown: false, controls: null },
  play: async ({ canvasElement }) => {
    const toggle = button(canvasElement);
    await expect(nameOf(toggle)).toBe('Show details');
    await expect(toggle).not.toHaveAttribute('aria-controls');
  },
};

/** The session list's toggle, with its keyboard shortcut for assistive technology. */
export const ListWithShortcut: Story = {
  args: { label: 'Hide session list', icon: 'sidebar', keyshortcuts: 'Control+Meta+S' },
  play: async ({ canvasElement }) => {
    await expect(button(canvasElement)).toHaveAttribute('aria-keyshortcuts', 'Control+Meta+S');
  },
};

/** From the keyboard: a real button, reached with Tab and pressed with Space or Return. */
export const Keyboard: Story = {
  render: () => ({
    setup() {
      const shown = ref(true);
      return () =>
        h(PanelToggle, {
          label: shown.value ? 'Hide session list' : 'Show session list',
          icon: 'sidebar',
          shown: shown.value,
          onToggle: () => {
            shown.value = !shown.value;
          },
        });
    },
  }),
  play: async ({ canvasElement }) => {
    await userEvent.tab();
    const toggle = button(canvasElement);
    await expect(toggle).toHaveFocus();
    await userEvent.keyboard(' ');
    await expect(nameOf(toggle)).toBe('Show session list');
    await userEvent.keyboard('{Enter}');
    await expect(nameOf(toggle)).toBe('Hide session list');
  },
};
