import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { ImageTile } from './images';
import ImageTiles from './ImageTiles.vue';

/**
 * A made-up picture, drawn here: a window with a title bar and a few rows, `width` × `height`.
 * Returned as a PNG `data:` URL, as the app hands images over.
 */
function picture(width: number, height: number, hue: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d');
  if (!context) return '';
  context.fillStyle = `hsl(${hue} 30% 92%)`;
  context.fillRect(0, 0, width, height);
  context.fillStyle = `hsl(${hue} 45% 45%)`;
  context.fillRect(0, 0, width, Math.round(height * 0.12));
  context.fillStyle = `hsl(${hue} 20% 70%)`;
  for (let row = 0; row < 5; row++) {
    const top = Math.round(height * (0.22 + row * 0.14));
    context.fillRect(Math.round(width * 0.08), top, Math.round(width * (0.84 - row * 0.1)), 8);
  }
  return canvas.toDataURL('image/png');
}

function shown(key: string, label: string, src: string): ImageTile {
  return { key, label, src, state: 'shown', note: null };
}

const meta = {
  title: 'Components/Conversation/ImageTiles',
  component: ImageTiles,
  args: { images: [] },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '560px' } }, [h(ImageTiles, args)]),
  }),
} satisfies Meta<typeof ImageTiles>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A wide screenshot and a tall one, each fitted into the same thumbnail. */
export const Shown: Story = {
  args: {
    images: [
      shown('a', 'Image 1 of 2, PNG, 48 KB', picture(960, 540, 210)),
      shown('b', 'Image 2 of 2, PNG, 31 KB', picture(360, 720, 140)),
    ],
  },
  play: async ({ canvasElement }) => {
    const tiles = canvasElement.querySelectorAll<HTMLButtonElement>('[data-test="image-tile"]');
    await expect(tiles).toHaveLength(2);
    const sizes = [...tiles].map((tile) => {
      const box = tile.getBoundingClientRect();
      return [box.width, box.height];
    });
    await expect(sizes).toEqual([
      [128, 96],
      [128, 96],
    ]);
    await expect(tiles[0]).toHaveAccessibleName('Open Image 1 of 2, PNG, 48 KB');
  },
};

/** Opened by keyboard, then closed with Escape: focus goes back to the thumbnail. */
export const OpenedByKeyboard: Story = {
  args: Shown.args,
  play: async ({ canvasElement }) => {
    const tile = canvasElement.querySelector<HTMLButtonElement>('[data-test="image-tile"]');
    const viewer = canvasElement.querySelector<HTMLDialogElement>('[data-test="image-viewer"]');
    if (!tile || !viewer) throw new Error('no tile or viewer');
    tile.focus();
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(viewer).toHaveAccessibleName('Image 1 of 2, PNG, 48 KB');
    await expect(viewer.querySelector('img')).toHaveAttribute('alt', 'Image 1 of 2, PNG, 48 KB');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await expect(document.activeElement).toBe(tile);

    // Its Close button closes it too.
    await userEvent.click(tile);
    await waitFor(() => expect(viewer.open).toBe(true));
    const close = canvasElement.querySelector<HTMLButtonElement>(
      '[data-test="image-viewer-close"]',
    );
    if (!close) throw new Error('no close button');
    await userEvent.click(close);
    await waitFor(() => expect(viewer.open).toBe(false));
    await expect(document.activeElement).toBe(tile);
  },
};

/** The larger view, open. */
export const Viewer: Story = {
  // The open view is modal: the thumbnail under it cannot be hit, as it should not. Its Close
  // button is still checked.
  parameters: { hitAreas: { exempt: ['[data-test="image-tile"]'] } },
  args: { images: [shown('a', 'Image 1 of 1, PNG, 48 KB', picture(960, 540, 210))] },
  play: async ({ canvasElement }) => {
    const tile = canvasElement.querySelector<HTMLButtonElement>('[data-test="image-tile"]');
    tile?.click();
    const viewer = canvasElement.querySelector<HTMLDialogElement>('[data-test="image-viewer"]');
    await waitFor(() => expect(viewer?.open).toBe(true));
  },
};

/** Still being read: the tile keeps its size. */
export const Loading: Story = {
  args: {
    images: [{ key: 'a', label: 'Image 1 of 1', src: null, state: 'loading', note: null }],
  },
  play: async ({ canvasElement }) => {
    const note = canvasElement.querySelector('[data-test="image-tile-note"]');
    await expect(note).toHaveTextContent('Loading image…');
    await expect(note).toHaveAttribute('aria-busy', 'true');
    const box = note?.getBoundingClientRect();
    await expect([box?.width, box?.height]).toEqual([128, 96]);
  },
};

/** Images that are never shown, and one that could not be read: each says why, with no button. */
export const NotShown: Story = {
  args: {
    images: [
      {
        key: 'a',
        label: 'Image 1 of 3',
        src: null,
        state: 'not_shown',
        note: 'Not shown: not a PNG, JPEG, GIF or WebP',
      },
      {
        key: 'b',
        label: 'Image 2 of 3',
        src: null,
        state: 'not_shown',
        note: 'Not shown: 14 MB, over the 10 MB limit',
      },
      {
        key: 'c',
        label: 'Image 3 of 3',
        src: null,
        state: 'failed',
        note: 'No longer in the transcript',
      },
    ],
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('[data-test="image-tile"]')).toBeNull();
    await expect(canvasElement.textContent).toContain('over the 10 MB limit');
  },
};

/** Shown and not shown together, wrapping in a narrow message. */
export const Mixed: Story = {
  args: {
    images: [
      shown('a', 'Image 1 of 4, PNG, 48 KB', picture(960, 540, 30)),
      { key: 'b', label: 'Image 2 of 4', src: null, state: 'loading', note: null },
      shown('c', 'Image 3 of 4, JPEG, 120 KB', picture(800, 800, 280)),
      {
        key: 'd',
        label: 'Image 4 of 4',
        src: null,
        state: 'not_shown',
        note: 'Not shown: not a PNG, JPEG, GIF or WebP',
      },
    ],
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '300px' } }, [h(ImageTiles, args)]),
  }),
};
