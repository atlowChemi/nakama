import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import { intersects, LOAD_MARGIN_MS, transitionMs } from '../../test-utils/layout';
import Tooltip from './Tooltip.vue';
import { HIDE_GRACE_MS, SHOW_DELAY_MS, type TooltipSlotProps } from './useTooltip';

/** The open tooltip, or null. */
function openTooltip(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-test="tooltip"][data-open]');
}

/** What is wrong with an open tooltip's place on screen, or null when nothing is. */
function placementProblem(tip: HTMLElement, trigger: Element): string | null {
  if (getComputedStyle(tip).opacity !== '1') return 'the tooltip is still fading in';
  const box = tip.getBoundingClientRect();
  if (box.width === 0 || box.height === 0) return 'the tooltip has no size';
  if (intersects(box, trigger.getBoundingClientRect())) return 'the tooltip covers its trigger';
  const inWindow =
    box.left >= 0 &&
    box.top >= 0 &&
    box.right <= window.innerWidth &&
    box.bottom <= window.innerHeight;
  return inWindow ? null : 'the tooltip is outside the window';
}

/** Waits for a tooltip to open and checks where it is: shown, beside its trigger, in the window. */
async function expectOpenBeside(trigger: Element, text: string): Promise<void> {
  const tip = await waitFor(
    () => {
      const open = openTooltip();
      if (!open) throw new Error('no tooltip is open');
      return open;
    },
    { timeout: SHOW_DELAY_MS + LOAD_MARGIN_MS },
  );
  await expect(tip).toHaveTextContent(text);
  // Placed (Floating UI runs after opening) and faded in, however long its fade is
  // (`--duration-fast`): beside the trigger, never on it, and in the window.
  await waitFor(
    () => {
      const problem = placementProblem(tip, trigger);
      if (problem) throw new Error(problem);
    },
    { timeout: transitionMs(tip) + LOAD_MARGIN_MS },
  );
}

/** Waits for every tooltip to close: after the grace period, when the pointer left. */
async function expectClosed(): Promise<void> {
  await waitFor(() => expect(openTooltip()).toBeNull(), {
    timeout: HIDE_GRACE_MS + LOAD_MARGIN_MS,
  });
}

function triggerOf(canvas: HTMLElement): HTMLElement {
  const element = canvas.querySelector<HTMLElement>('[data-test="trigger"]');
  if (!element) throw new Error('the story has no trigger');
  return element;
}

/** An icon button the tooltip names (`mode: 'label'`), as in the sidebar's rail. */
function iconButton(tip: TooltipSlotProps) {
  return h(
    'button',
    {
      ref: tip.trigger,
      ...tip.attrs,
      type: 'button',
      class: 'btn',
      // Square, at least 44 px wide (Q31), like the sidebar's rail icons.
      style: { minWidth: '44px', padding: '0' },
      'data-test': 'trigger',
    },
    [h('span', { 'aria-hidden': 'true' }, '⚙')],
  );
}

/** Text in a fixed-width box, cut off with an ellipsis when it does not fit. */
function clippedText(tip: TooltipSlotProps, text: string) {
  return h(
    'p',
    {
      ref: tip.trigger,
      ...tip.attrs,
      'data-test': 'trigger',
      style: {
        width: '200px',
        margin: '0',
        overflow: 'hidden',
        textOverflow: 'ellipsis',
        whiteSpace: 'nowrap',
      },
    },
    text,
  );
}

/**
 * The designed tooltip (SHL-1): a popover in the top layer, placed by Floating UI, opening on
 * hover or focus after a short delay.
 */
const meta = {
  title: 'Components/Tooltip',
  component: Tooltip,
  args: { text: 'Settings', mode: 'label', placement: 'top' },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { padding: '48px' } }, [
        h(Tooltip, args, { default: (tip: TooltipSlotProps) => iconButton(tip) }),
      ]),
  }),
} satisfies Meta<typeof Tooltip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Hovering the trigger opens the tooltip after the delay. */
export const Hover: Story = {
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    await expect(button).toHaveAccessibleName('Settings');
    await userEvent.unhover(button);
    await expectClosed();
  },
};

/** Focus from the keyboard opens it too, and Esc closes it. */
export const Focus: Story = {
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.tab();
    await expect(button).toHaveFocus();
    await expectOpenBeside(button, 'Settings');
    await userEvent.keyboard('{Escape}');
    await expectClosed();
  },
};

/** Placed to the right, as the sidebar's rail does. */
export const Right: Story = {
  args: { placement: 'right' },
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    const tip = openTooltip();
    await expect(tip?.getBoundingClientRect().left).toBeGreaterThanOrEqual(
      button.getBoundingClientRect().right,
    );
  },
};

/** A text button the tooltip describes (`mode: 'description'`): it adds to the button's name. */
export const Description: Story = {
  args: { text: 'Saves a copy first', mode: 'description' },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { padding: '48px' } }, [
        h(Tooltip, args, {
          default: (tip: TooltipSlotProps) =>
            h(
              'button',
              {
                ref: tip.trigger,
                ...tip.attrs,
                type: 'button',
                class: 'btn',
                'data-test': 'trigger',
              },
              'Save',
            ),
        }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Saves a copy first');
    // Left open, so axe checks the page with it: named "Save", described by the tooltip.
    await expect(button).toHaveAccessibleName('Save');
    await expect(button).toHaveAccessibleDescription('Saves a copy first');
  },
};

const LONG = 'Review the release notes and update the changelog before tagging';

/** Text cut off on screen: the tooltip shows it in full (hidden from screen readers). */
export const Truncated: Story = {
  args: { text: LONG, mode: 'redundant', onlyWhenTruncated: true },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { padding: '48px' } }, [
        h(Tooltip, args, { default: (tip: TooltipSlotProps) => clippedText(tip, LONG) }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const text = triggerOf(canvasElement);
    await expect(text.scrollWidth).toBeGreaterThan(text.clientWidth);
    await userEvent.hover(text);
    await expectOpenBeside(text, LONG);
    await expect(openTooltip()).toHaveAttribute('aria-hidden', 'true');
  },
};

/** The same text, fitting its box: nothing to show, so it never opens. */
export const NotTruncated: Story = {
  args: { text: 'Release notes', mode: 'redundant', onlyWhenTruncated: true },
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { padding: '48px' } }, [
        h(Tooltip, args, {
          default: (tip: TooltipSlotProps) => clippedText(tip, 'Release notes'),
        }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const text = triggerOf(canvasElement);
    await expect(text.scrollWidth).toBeLessThanOrEqual(text.clientWidth);
    await userEvent.hover(text);
    await new Promise((resolve) => {
      setTimeout(resolve, SHOW_DELAY_MS + 200);
    });
    await expect(openTooltip()).toBeNull();
  },
};
