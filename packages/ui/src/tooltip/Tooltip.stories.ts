import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import { intersects, LOAD_MARGIN_MS, transitionMs } from '../test-utils/layout';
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
  // Faded in, however long its fade is (`--duration-fast`): beside the trigger, never on it, and
  // in the window.
  await waitFor(
    () => {
      const problem = placementProblem(tip, trigger);
      if (problem) throw new Error(problem);
    },
    { timeout: transitionMs(tip) + LOAD_MARGIN_MS },
  );
}

/** The space between the trigger and the tooltip, and kept free at the window's edges. */
const GAP_PX = 8;
/** Rounding slack for comparing layout positions, in CSS pixels. */
const EPSILON_PX = 0.5;

type Side = 'top' | 'right' | 'bottom' | 'left';

/** Which side of `trigger` the open tooltip is on, and how far from it. */
function sideOf(tip: HTMLElement, trigger: Element): { side: Side; gap: number } | null {
  const box = tip.getBoundingClientRect();
  const anchor = trigger.getBoundingClientRect();
  const gaps: [Side, number][] = [
    ['top', anchor.top - box.bottom],
    ['bottom', box.top - anchor.bottom],
    ['left', anchor.left - box.right],
    ['right', box.left - anchor.right],
  ];
  const found = gaps.find(([, gap]) => gap >= -EPSILON_PX);
  return found ? { side: found[0], gap: found[1] } : null;
}

/** Checks the open tooltip is on `side` of `trigger`, GAP_PX away, and GAP_PX inside the window. */
async function expectOnSide(trigger: Element, side: Side): Promise<HTMLElement> {
  const tip = openTooltip();
  if (!tip) throw new Error('no tooltip is open');
  const placed = sideOf(tip, trigger);
  await expect(placed?.side).toBe(side);
  await expect(placed?.gap).toBeCloseTo(GAP_PX, 0);
  const box = tip.getBoundingClientRect();
  const room = Math.min(
    box.left,
    box.top,
    window.innerWidth - box.right,
    window.innerHeight - box.bottom,
  );
  await expect(room).toBeGreaterThanOrEqual(GAP_PX - EPSILON_PX);
  return tip;
}

/** How many lines the tooltip's text wraps onto. */
function lineCount(tip: HTMLElement): number {
  const range = document.createRange();
  range.selectNodeContents(tip);
  return new Set([...range.getClientRects()].map((line) => Math.round(line.top))).size;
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
 * The icon button, pinned to a place in the window (`position: fixed`), such as a corner. Keep it
 * a few pixels in from an edge above or below: its hit area reaches 5 px past its box (base.css),
 * and the window would cut that off.
 */
function pinnedButton(place: Record<string, string>): NonNullable<Story['render']> {
  return (args) => ({
    setup: () => () =>
      h('div', { style: { position: 'fixed', ...place } }, [
        h(Tooltip, args, { default: (tip: TooltipSlotProps) => iconButton(tip) }),
      ]),
  });
}

/**
 * The designed tooltip (SHL-1): a popover in the top layer, placed by CSS anchor positioning,
 * opening on hover or focus after a short delay.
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
    await expectOnSide(button, 'right');
  },
};

/** On top by default, the gap away, centred on the trigger. */
export const Top: Story = {
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    const tip = await expectOnSide(button, 'top');
    const box = tip.getBoundingClientRect();
    const anchor = button.getBoundingClientRect();
    await expect((box.left + box.right) / 2).toBeCloseTo((anchor.left + anchor.right) / 2, 0);
  },
};

/** Asked for below, near the bottom of the window: no room there, so it flips above. */
export const FlipsAtBottom: Story = {
  args: { placement: 'bottom' },
  render: pinnedButton({ bottom: '8px', left: '50%' }),
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    await expectOnSide(button, 'top');
  },
};

/** Asked for on the right, at the window's right edge: it flips to the left. */
export const FlipsAtRightEdge: Story = {
  args: { placement: 'right' },
  render: pinnedButton({ right: '0', top: '50%' }),
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    await expectOnSide(button, 'left');
  },
};

/**
 * Asked for on the right, a little in from the window's right edge: there is some room there, but
 * not enough for its text on one line. It flips to the left instead of squeezing into the gap.
 */
export const FlipsNearRightEdge: Story = {
  args: { placement: 'right' },
  render: pinnedButton({ right: '60px', top: '50%' }),
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings');
    const tip = await expectOnSide(button, 'left');
    await expect(lineCount(tip)).toBe(1);
  },
};

/**
 * Near the top-left corner, asked for on top: it flips below, and slides right off its centred
 * place to keep the gap from the window's left edge.
 */
export const NearCorner: Story = {
  args: { text: 'Settings for this window and every new one' },
  render: pinnedButton({ top: '8px', left: '8px' }),
  play: async ({ canvasElement }) => {
    const button = triggerOf(canvasElement);
    await userEvent.hover(button);
    await expectOpenBeside(button, 'Settings for this window and every new one');
    const tip = await expectOnSide(button, 'bottom');
    await expect(tip.getBoundingClientRect().left).toBeCloseTo(GAP_PX, 0);
  },
};

/**
 * Several triggers, as in the sidebar's rail: each tooltip is anchored to its own trigger. The
 * second opens at once (one was just open) and beside the second trigger, not the first.
 */
export const Several: Story = {
  args: { placement: 'right' },
  render: (args) => ({
    setup: () => () =>
      h(
        'div',
        { style: { padding: '48px', display: 'grid', gap: '8px', justifyItems: 'start' } },
        ['Home', 'Sessions', 'Settings'].map((text) =>
          h(Tooltip, { ...args, text }, { default: (tip: TooltipSlotProps) => iconButton(tip) }),
        ),
      ),
  }),
  play: async ({ canvasElement }) => {
    const [first, second] = canvasElement.querySelectorAll<HTMLElement>('[data-test="trigger"]');
    if (!first || !second) throw new Error('the story has fewer than two triggers');
    await userEvent.hover(first);
    await expectOpenBeside(first, 'Home');
    await expectOnSide(first, 'right');
    await userEvent.hover(second);
    await expectOpenBeside(second, 'Sessions');
    await expectOnSide(second, 'right');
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
