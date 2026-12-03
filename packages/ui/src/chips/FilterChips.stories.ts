import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h, ref } from 'vue';

import { overlaps } from '../test-utils/layout';
import type { FilterChip } from './chips';
import FilterChips from './FilterChips.vue';

const CHIPS: readonly FilterChip[] = [
  { id: 'all', label: 'All', count: 9 },
  { id: 'needs_you', label: 'Needs you', count: 3 },
  { id: 'working', label: 'Working', count: 3 },
  { id: 'idle', label: 'Idle', count: 3 },
];

function chips(canvas: HTMLElement): HTMLButtonElement[] {
  return [...canvas.querySelectorAll<HTMLButtonElement>('[data-test="filter-chip"]')];
}

function pressed(canvas: HTMLElement): string[] {
  return chips(canvas)
    .filter((chip) => chip.getAttribute('aria-pressed') === 'true')
    .map((chip) => chip.textContent?.trim() ?? '');
}

/**
 * Filter chips with counts, one in effect at a time (the Agents board): toggle buttons in a named
 * group, drawn 36 px tall with a 44 px hit area (Q31), wrapping onto more rows when narrow.
 */
const meta = {
  title: 'Components/Chips/FilterChips',
  component: FilterChips,
  args: { chips: CHIPS, selected: 'all', label: 'Filter sessions by status', onPick: fn() },
} satisfies Meta<typeof FilterChips>;

export default meta;
type Story = StoryObj<typeof meta>;

/** All in effect. Each chip says its count, as screen readers hear it. */
export const Default: Story = {
  play: async ({ canvasElement, args }) => {
    await expect(pressed(canvasElement)).toEqual(['All 9']);
    await expect(chips(canvasElement).map((chip) => chip.getBoundingClientRect().height)).toEqual([
      36, 36, 36, 36,
    ]);
    await userEvent.click(chips(canvasElement)[2]!);
    await expect(args.onPick).toHaveBeenCalledWith('working');
  },
};

/** Another chip in effect, filled with the text colour. */
export const Selected: Story = { args: { selected: 'needs_you' } };

/** Picked with the keyboard: Tab reaches each chip, Space presses it, and one stays in effect. */
export const Keyboard: Story = {
  render: (args) => ({
    setup() {
      const selected = ref('all');
      return () =>
        h(FilterChips, {
          ...args,
          selected: selected.value,
          onPick: (id: string) => {
            selected.value = id;
          },
        });
    },
  }),
  play: async ({ canvasElement }) => {
    chips(canvasElement)[0]!.focus();
    await userEvent.tab();
    await userEvent.keyboard(' ');
    await expect(pressed(canvasElement)).toEqual(['Needs you 3']);
    await expect(document.activeElement).toBe(chips(canvasElement)[1]);
  },
};

/** A narrow column: the chips wrap, and no two hit areas overlap across rows. */
export const Wrapped: Story = {
  args: {
    chips: [...CHIPS, { id: 'unread', label: 'Unread', count: 12 }],
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { width: '220px' } }, [h(FilterChips, args)]),
  }),
  play: async ({ canvasElement }) => {
    const tops = new Set(chips(canvasElement).map((chip) => chip.getBoundingClientRect().top));
    await expect(tops.size).toBeGreaterThan(1);
    await expect(overlaps(chips(canvasElement))).toEqual([]);
  },
};
