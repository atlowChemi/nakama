import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { eachFrame, LOAD_MARGIN_MS, overlaps } from '../test-utils/layout';
import MasonryGrid from './MasonryGrid.vue';

/** Card heights, in lines of text: different enough that a plain grid would leave gaps. */
const LINES = [2, 6, 3, 8, 1, 4, 5, 2, 7];

function cards(canvas: HTMLElement): HTMLElement[] {
  return [...canvas.querySelectorAll<HTMLElement>('[data-test="card"]')];
}

/**
 * Cards packed into columns (useMasonry). The story checks, in real WebKit, that no two cards
 * overlap in any frame, at the window's width and at a narrow one.
 */
const meta = {
  title: 'Components/Layout/MasonryGrid',
  component: MasonryGrid,
  render: () => ({
    setup: () => () =>
      h('div', { 'data-test': 'frame' }, [
        h(MasonryGrid, null, () =>
          LINES.map((lines, index) =>
            h(
              'article',
              {
                key: index,
                'data-test': 'card',
                style: {
                  padding: '12px 16px',
                  border: '1px solid var(--color-border)',
                  borderRadius: 'var(--radius-lg)',
                  background: 'var(--color-surface)',
                },
              },
              [
                h('h2', { style: { fontSize: 'var(--text-base)' } }, `Card ${index + 1}`),
                ...Array.from({ length: lines }, (_, line) => h('p', `Line ${line + 1}`)),
              ],
            ),
          ),
        ),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const grid = canvasElement.querySelector('.masonry');
    await waitFor(() => expect(grid).toHaveClass('is-masonry'), { timeout: LOAD_MARGIN_MS });
    const columns = new Set(cards(canvasElement).map((card) => card.offsetLeft));
    await expect(columns.size).toBeGreaterThan(1);
    await expect(await eachFrame(12, () => overlaps(cards(canvasElement)))).toEqual([]);

    const frame = canvasElement.querySelector<HTMLElement>('[data-test="frame"]');
    if (frame) frame.style.width = '420px';
    await expect(await eachFrame(12, () => overlaps(cards(canvasElement)))).toEqual([]);
    await expect(new Set(cards(canvasElement).map((card) => card.offsetLeft)).size).toBe(1);
  },
} satisfies Meta<typeof MasonryGrid>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Cards: Story = {};
