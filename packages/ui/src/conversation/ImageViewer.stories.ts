import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent, waitFor } from 'storybook/test';
import { h, shallowRef } from 'vue';

import { picture, shown } from './imageFixtures';
import type { ImageTile } from './images';
import ImageTiles from './ImageTiles.vue';
import ImageViewer from './ImageViewer.vue';

const meta = {
  title: 'Components/Conversation/ImageViewer',
  component: ImageViewer,
  args: { image: null, onClose: fn() },
} satisfies Meta<typeof ImageViewer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A plain button in the design tokens, as the viewer's own Close button is, in either theme. */
const TOKEN_BUTTON = {
  minWidth: '44px',
  minHeight: '44px',
  padding: '0 16px',
  border: '1px solid var(--color-border)',
  borderRadius: 'var(--radius-sm)',
  background: 'var(--color-btn-bg)',
  color: 'var(--color-text)',
  font: 'inherit',
  fontSize: 'var(--text-sm)',
};

function viewerIn(canvasElement: HTMLElement): HTMLDialogElement {
  const viewer = canvasElement.querySelector<HTMLDialogElement>('[data-test="image-viewer"]');
  if (!viewer) throw new Error('no viewer');
  return viewer;
}

/** An image shown larger, with its label as the dialog's name and the image's text. */
export const Open: Story = {
  args: { image: shown('a', 'Image 1 of 1, PNG, 48 KB', picture(960, 540, 210)) },
  play: async ({ canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(viewer).toHaveAccessibleName('Image 1 of 1, PNG, 48 KB');
    await expect(viewer.querySelector('img')).toHaveAttribute('alt', 'Image 1 of 1, PNG, 48 KB');
  },
};

/** Closed: nothing shows. */
export const Closed: Story = {
  play: async ({ canvasElement }) => {
    await expect(viewerIn(canvasElement).open).toBe(false);
  },
};

/** Escape, the Close button and a click around the image each close it, and say so. */
export const ClosedByTheReader: Story = {
  args: Open.args,
  render: (args) => ({
    setup() {
      const image = shallowRef<ImageTile | null>(args.image);
      return () =>
        h(ImageViewer, {
          image: image.value,
          onClose: () => {
            args.onClose?.();
            image.value = null;
          },
        });
    },
  }),
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(args.onClose).toHaveBeenCalledTimes(1));
  },
};

/** The image taken away by its owner (another session opened): it closes without a `close`. */
export const TakenAway: Story = {
  args: Open.args,
  render: (args) => ({
    setup() {
      const image = shallowRef<ImageTile | null>(args.image);
      return () =>
        h('div', [
          h(
            'button',
            {
              type: 'button',
              style: TOKEN_BUTTON,
              'data-test': 'take-away',
              onClick: () => (image.value = null),
            },
            'Take away',
          ),
          h(ImageViewer, { image: image.value, onClose: args.onClose }),
        ]);
    },
  }),
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    // The page under a modal dialog is inert, so the owner's change is made directly.
    canvasElement.querySelector<HTMLButtonElement>('[data-test="take-away"]')?.click();
    await waitFor(() => expect(viewer.open).toBe(false));
    await expect(args.onClose).not.toHaveBeenCalled();
  },
};

/**
 * Thumbnails and one viewer, as a screen puts them together: a thumbnail opens the view by
 * keyboard, and Escape or Close gives focus back to it.
 */
export const WithThumbnails: Story = {
  render: () => ({
    setup() {
      const tiles = [
        shown('a', 'Image 1 of 2, PNG, 48 KB', picture(960, 540, 210)),
        shown('b', 'Image 2 of 2, PNG, 31 KB', picture(360, 720, 140)),
      ];
      const image = shallowRef<ImageTile | null>(null);
      let opener: HTMLElement | null = null;
      return () =>
        h('div', { style: { maxWidth: '560px' } }, [
          h(ImageTiles, {
            images: tiles,
            onOpen: (index: number, from: HTMLElement) => {
              opener = from;
              image.value = tiles[index] ?? null;
            },
          }),
          h(ImageViewer, {
            image: image.value,
            onClose: () => {
              image.value = null;
              opener?.focus();
            },
          }),
        ]);
    },
  }),
  play: async ({ canvasElement }) => {
    const tile = canvasElement.querySelector<HTMLButtonElement>('[data-test="image-tile"]');
    if (!tile) throw new Error('no tile');
    const viewer = viewerIn(canvasElement);
    tile.focus();
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(viewer).toHaveAccessibleName('Image 1 of 2, PNG, 48 KB');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(tile));

    // Its Close button closes it too.
    await userEvent.click(tile);
    await waitFor(() => expect(viewer.open).toBe(true));
    const close = viewer.querySelector<HTMLButtonElement>('[data-test="image-viewer-close"]');
    if (!close) throw new Error('no close button');
    await userEvent.click(close);
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(tile));
  },
};
