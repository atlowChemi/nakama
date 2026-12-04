import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h, ref } from 'vue';

import { LOAD_MARGIN_MS } from '../test-utils/layout';
import { atBottom } from './virtual';
import VirtualFeed from './VirtualFeed.vue';

/** Each story's list, so its play function can add items. */
let items = ref<string[]>([]);

function keys(count: number, from = 0): string[] {
  return Array.from({ length: count }, (_, index) => `item-${from + index}`);
}

/** Items of several heights, as a conversation's are. */
function height(key: string): number {
  const index = Number(key.slice('item-'.length));
  return 40 + (index % 7) * 14;
}

function scroller(canvas: HTMLElement): HTMLElement {
  const found = canvas.querySelector<HTMLElement>('.virtual-feed-scroller');
  if (!found) throw new Error('no scroller');
  return found;
}

function rendered(canvas: HTMLElement): string[] {
  return [...canvas.querySelectorAll('[data-virtual-key]')].map(
    (item) => item.getAttribute('data-virtual-key') ?? '',
  );
}

function shownAtBottom(element: HTMLElement): boolean {
  return atBottom(element.scrollTop, element.clientHeight, element.scrollHeight);
}

function append(count: number): void {
  items.value = [...items.value, ...keys(count, items.value.length)];
}

/**
 * A long list of items of different heights that renders only those near the visible part
 * (PRD 08 FR-7). It opens at its bottom and follows new items there; scrolled up, it stays put
 * and offers "Jump to latest" (FR-6).
 */
const meta = {
  title: 'Components/Conversation/VirtualFeed',
  component: VirtualFeed,
  args: { keys: [], label: 'Conversation' },
  parameters: { padded: false },
  render: (args) => ({
    setup() {
      items = ref(args.keys.length > 0 ? [...args.keys] : keys(200));
      return () =>
        h('div', { style: { display: 'flex', flexDirection: 'column', height: '420px' } }, [
          h(
            VirtualFeed,
            { ...args, keys: items.value, style: { flex: '1' } },
            {
              default: ({ itemKey }: { itemKey: string }) =>
                h(
                  'div',
                  {
                    style: {
                      height: `${height(itemKey)}px`,
                      padding: '8px 16px',
                      borderBottom: '1px solid var(--color-border)',
                    },
                  },
                  itemKey,
                ),
            },
          ),
        ]);
    },
  }),
} satisfies Meta<typeof VirtualFeed>;

export default meta;
type Story = StoryObj<typeof meta>;

const wait = { timeout: LOAD_MARGIN_MS };

/** It opens at the bottom, and new items keep the bottom in view. */
export const FollowsTheBottom: Story = {
  play: async ({ canvasElement }) => {
    const element = scroller(canvasElement);
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-199'), wait);
    await waitFor(() => expect(shownAtBottom(element)).toBe(true), wait);
    append(3);
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-202'), wait);
    await waitFor(() => expect(shownAtBottom(element)).toBe(true), wait);
    await expect(canvasElement.querySelector('[data-test="jump-to-latest"]')).toBeNull();
  },
};

/** Scrolled up, it stays where the reader is while items arrive, and offers to jump back. */
export const ScrolledUpStaysPut: Story = {
  play: async ({ canvasElement }) => {
    const element = scroller(canvasElement);
    await waitFor(() => expect(shownAtBottom(element)).toBe(true), wait);
    element.scrollTop = 0;
    element.dispatchEvent(new Event('scroll'));
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-0'), wait);
    append(5);
    await waitFor(() => expect(element.scrollTop).toBeLessThan(10), wait);
    await expect(rendered(canvasElement)).toContain('item-0');
    const jump = await waitFor(() => {
      const button = canvasElement.querySelector<HTMLButtonElement>('[data-test="jump-to-latest"]');
      if (!button) throw new Error('no Jump to latest');
      return button;
    }, wait);
    await userEvent.click(jump);
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-204'), wait);
    await waitFor(() => expect(shownAtBottom(element)).toBe(true), wait);
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="jump-to-latest"]')).toBeNull(),
      wait,
    );
  },
};

/** A small scroll up, well inside the bottom's slack, still stops following: new items wait. */
export const NudgedUpStaysPut: Story = {
  play: async ({ canvasElement }) => {
    const element = scroller(canvasElement);
    await waitFor(() => expect(shownAtBottom(element)).toBe(true), wait);
    // Let the list's own scrolls to the bottom settle first.
    await new Promise((resolve) => {
      setTimeout(resolve, 100);
    });
    const nudged = element.scrollTop - 5;
    element.scrollTop = nudged;
    element.dispatchEvent(new Event('scroll'));
    await waitFor(
      () => expect(canvasElement.querySelector('[data-test="jump-to-latest"]')).not.toBeNull(),
      wait,
    );
    const before = element.scrollTop;
    append(5);
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-199'), wait);
    await new Promise((resolve) => {
      setTimeout(resolve, 100);
    });
    await expect(Math.abs(element.scrollTop - before)).toBeLessThan(2);
    await expect(shownAtBottom(element)).toBe(false);
  },
};

/** Ten thousand items: only a few dozen are in the page, and the list says how many there are. */
export const Long: Story = {
  args: { keys: keys(10_000) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rendered(canvasElement)).toContain('item-9999'), wait);
    await expect(rendered(canvasElement).length).toBeLessThan(60);
    const last = canvasElement.querySelector('[data-virtual-key="item-9999"]');
    await expect(last).toHaveAttribute('aria-setsize', '10000');
    await expect(last).toHaveAttribute('aria-posinset', '10000');
  },
};
