import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h } from 'vue';

import { picture, shown } from './imageFixtures';
import { imageTileAt } from './images';
import ImageTiles from './ImageTiles.vue';

const meta = {
  title: 'Components/Conversation/ImageTiles',
  component: ImageTiles,
  args: { images: [], onOpen: fn() },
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

/**
 * A click, Enter or Space asks for the larger view, naming the thumbnail to go back to; the other
 * thumbnails of the message are found from it.
 */
export const Opens: Story = {
  args: Shown.args,
  play: async ({ args, canvasElement }) => {
    const tiles = canvasElement.querySelectorAll<HTMLButtonElement>('[data-test="image-tile"]');
    await userEvent.click(tiles[1]!);
    await expect(args.onOpen).toHaveBeenLastCalledWith(1, tiles[1]);
    tiles[0]!.focus();
    await userEvent.keyboard('{Enter}');
    await expect(args.onOpen).toHaveBeenLastCalledWith(0, tiles[0]);
    await userEvent.keyboard(' ');
    await expect(args.onOpen).toHaveBeenCalledTimes(3);
    // The larger view finds its way back to any thumbnail of the message from the one it opened.
    await expect(imageTileAt(tiles[0]!, 1)).toBe(tiles[1]);
    await expect(imageTileAt(tiles[1]!, 5)).toBeNull();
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
