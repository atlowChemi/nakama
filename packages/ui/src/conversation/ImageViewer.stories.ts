import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent, waitFor } from 'storybook/test';
import { h, shallowRef } from 'vue';

import { picture, shown } from './imageFixtures';
import { imageTileAt, type ImageTile } from './images';
import ImageTiles from './ImageTiles.vue';
import ImageViewer from './ImageViewer.vue';

const meta = {
  title: 'Components/Conversation/ImageViewer',
  component: ImageViewer,
  args: { images: [], index: null, onClose: fn(), 'onUpdate:index': fn() },
} satisfies Meta<typeof ImageViewer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One image, as a message with a single pasted screenshot has. */
const ONE: readonly ImageTile[] = [shown('a', 'Image 1 of 1, PNG, 48 KB', picture(960, 540, 210))];

/** Three images of one message: a wide screenshot, a tall one and a square one. */
const THREE: readonly ImageTile[] = [
  shown('a', 'Image 1 of 3, PNG, 48 KB', picture(960, 540, 210)),
  shown('b', 'Image 2 of 3, PNG, 31 KB', picture(360, 720, 140)),
  shown('c', 'Image 3 of 3, PNG, 22 KB', picture(600, 600, 30)),
];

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

/** The viewer's part `test` (its `data-test`), or null when it is not drawn. */
function part(viewer: HTMLElement, test: string): HTMLElement | null {
  return viewer.querySelector<HTMLElement>(`[data-test="${test}"]`);
}

/** The viewer as an owner holds it: it moves to the image asked for and closes when asked. */
function owned(args: {
  images: readonly ImageTile[];
  index: number | null;
  onClose?: () => void;
  'onUpdate:index'?: (index: number) => void;
}) {
  return {
    setup() {
      const index = shallowRef(args.index);
      return () =>
        h(ImageViewer, {
          images: args.images,
          index: index.value,
          'onUpdate:index': (to: number) => {
            args['onUpdate:index']?.(to);
            index.value = to;
          },
          onClose: () => {
            args.onClose?.();
            index.value = null;
          },
        });
    },
  };
}

function viewerIn(canvasElement: HTMLElement): HTMLDialogElement {
  const viewer = canvasElement.querySelector<HTMLDialogElement>('[data-test="image-viewer"]');
  if (!viewer) throw new Error('no viewer');
  return viewer;
}

/** An image shown larger, with its label as the dialog's name and the image's text. */
export const Open: Story = {
  args: { images: ONE, index: 0 },
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(viewer).toHaveAccessibleName('Image 1 of 1, PNG, 48 KB');
    await expect(viewer.querySelector('img')).toHaveAttribute('alt', 'Image 1 of 1, PNG, 48 KB');
    // A single image has nothing to move to: no position, no Previous or Next, and the arrow
    // keys do nothing.
    await expect(part(viewer, 'image-viewer-position')).toBeNull();
    await expect(part(viewer, 'image-viewer-previous')).toBeNull();
    await expect(part(viewer, 'image-viewer-next')).toBeNull();
    await expect(document.activeElement).toBe(part(viewer, 'image-viewer-close'));
    await userEvent.keyboard('{ArrowRight}{ArrowLeft}');
    await expect(args['onUpdate:index']).not.toHaveBeenCalled();
    await expect(viewer.open).toBe(true);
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
  render: owned,
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(args.onClose).toHaveBeenCalledTimes(1));
  },
};

/**
 * Three images of one message: the Left and Right arrow keys move among them, the position
 * says where, and the status line says which image is shown. They stop at either end.
 */
export const Several: Story = {
  args: { images: THREE, index: 0 },
  render: owned,
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    const position = () => part(viewer, 'image-viewer-position')?.textContent;
    const status = () => part(viewer, 'image-viewer-status')?.textContent?.trim();
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(position()).toBe('1 of 3');
    await expect(status()).toBe('');
    // At the first image there is nothing before it.
    await expect(part(viewer, 'image-viewer-previous')).toHaveAttribute('aria-disabled', 'true');
    await expect(part(viewer, 'image-viewer-next')).not.toHaveAttribute('aria-disabled');
    await userEvent.keyboard('{ArrowLeft}');
    await expect(args['onUpdate:index']).not.toHaveBeenCalled();

    await userEvent.keyboard('{ArrowRight}');
    await waitFor(() => expect(position()).toBe('2 of 3'));
    await expect(viewer).toHaveAccessibleName('Image 2 of 3, PNG, 31 KB');
    await expect(viewer.querySelector('img')).toHaveAttribute('alt', 'Image 2 of 3, PNG, 31 KB');
    await expect(status()).toBe('Image 2 of 3, PNG, 31 KB');
    await expect(part(viewer, 'image-viewer-previous')).not.toHaveAttribute('aria-disabled');

    // At the last image it stops: no wrapping round to the first.
    await userEvent.keyboard('{ArrowRight}');
    await waitFor(() => expect(position()).toBe('3 of 3'));
    await expect(part(viewer, 'image-viewer-next')).toHaveAttribute('aria-disabled', 'true');
    await userEvent.keyboard('{ArrowRight}');
    await expect(position()).toBe('3 of 3');
    await expect(args['onUpdate:index']).toHaveBeenCalledTimes(2);

    // An arrow with a modifier is left alone.
    await userEvent.keyboard('{Shift>}{ArrowLeft}{/Shift}');
    await expect(position()).toBe('3 of 3');

    await userEvent.keyboard('{ArrowLeft}{ArrowLeft}');
    await waitFor(() => expect(position()).toBe('1 of 3'));
    await expect(status()).toBe('Image 1 of 3, PNG, 48 KB');
    await expect(viewer.open).toBe(true);

    // Escape still closes it, and the status line is cleared.
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await expect(args.onClose).toHaveBeenCalledTimes(1);
    await expect(status()).toBe('');
  },
};

/** Previous and Next do the same with the mouse, and do nothing at either end. */
export const PreviousAndNext: Story = {
  args: { images: THREE, index: 1 },
  render: owned,
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    const position = () => part(viewer, 'image-viewer-position')?.textContent;
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(position()).toBe('2 of 3');
    const previous = part(viewer, 'image-viewer-previous');
    const next = part(viewer, 'image-viewer-next');
    if (!previous || !next) throw new Error('no Previous or Next button');
    await expect(previous).toHaveAccessibleName('Previous image');
    await expect(next).toHaveAccessibleName('Next image');

    await userEvent.click(next);
    await waitFor(() => expect(position()).toBe('3 of 3'));
    // Disabled at the end, it keeps focus, so the next press is not lost.
    await expect(next).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(next);
    await expect(position()).toBe('3 of 3');

    await userEvent.click(previous);
    await waitFor(() => expect(position()).toBe('2 of 3'));
    await userEvent.click(previous);
    await waitFor(() => expect(position()).toBe('1 of 3'));
    await expect(previous).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(previous);
    await expect(position()).toBe('1 of 3');
    await expect(args['onUpdate:index']).toHaveBeenCalledTimes(3);
    await expect(viewer.open).toBe(true);
    await expect(args.onClose).not.toHaveBeenCalled();
  },
};

/** An image still being read, or one that could not be, is neither counted nor stepped to. */
export const StepsOverImagesNotShown: Story = {
  args: {
    images: [
      THREE[0]!,
      { key: 'b', label: 'Image 2 of 3', src: null, state: 'failed', note: 'Could not be read' },
      shown('c', 'Image 3 of 3, PNG, 22 KB', picture(600, 600, 30)),
    ],
    index: 0,
  },
  render: owned,
  play: async ({ canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    const position = () => part(viewer, 'image-viewer-position')?.textContent;
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(position()).toBe('1 of 2');
    await userEvent.keyboard('{ArrowRight}');
    await waitFor(() => expect(position()).toBe('2 of 2'));
    await expect(viewer).toHaveAccessibleName('Image 3 of 3, PNG, 22 KB');
    await expect(part(viewer, 'image-viewer-next')).toHaveAttribute('aria-disabled', 'true');
    await userEvent.keyboard('{ArrowLeft}');
    await waitFor(() => expect(position()).toBe('1 of 2'));
  },
};

/** Of three images only one shows: nothing to move to, so no position, Previous or Next. */
export const OnlyOneShows: Story = {
  args: {
    images: [
      { key: 'a', label: 'Image 1 of 3', src: null, state: 'loading', note: null },
      THREE[1]!,
      { key: 'c', label: 'Image 3 of 3', src: null, state: 'not_shown', note: 'Not shown' },
    ],
    index: 1,
  },
  render: owned,
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(part(viewer, 'image-viewer-position')).toBeNull();
    await expect(part(viewer, 'image-viewer-previous')).toBeNull();
    await expect(part(viewer, 'image-viewer-next')).toBeNull();
    await userEvent.keyboard('{ArrowLeft}{ArrowRight}');
    await expect(args['onUpdate:index']).not.toHaveBeenCalled();
  },
};

/**
 * The owner's images change while the view is open: an image that finishes loading can then be
 * moved to, and when the image shown goes, the view closes and says so.
 */
export const FollowsTheMessage: Story = {
  args: { images: THREE, index: 0 },
  render: (args) => ({
    setup() {
      const loading: ImageTile = { ...THREE[1]!, src: null, state: 'loading' };
      const images = shallowRef<readonly ImageTile[]>([THREE[0]!, loading]);
      const index = shallowRef<number | null>(args.index);
      // The page under a modal dialog is inert, so the play function uses these directly.
      const change = (to: readonly ImageTile[]) => () => (images.value = to);
      return () =>
        h('div', [
          h('button', {
            type: 'button',
            hidden: true,
            'data-test': 'loaded',
            onClick: change([THREE[0]!, THREE[1]!]),
          }),
          h('button', {
            type: 'button',
            hidden: true,
            'data-test': 'gone',
            onClick: change([THREE[0]!]),
          }),
          h(ImageViewer, {
            images: images.value,
            index: index.value,
            'onUpdate:index': (to: number) => (index.value = to),
            onClose: () => {
              args.onClose?.();
              index.value = null;
            },
          }),
        ]);
    },
  }),
  play: async ({ args, canvasElement }) => {
    const viewer = viewerIn(canvasElement);
    const position = () => part(viewer, 'image-viewer-position')?.textContent;
    const press = (test: string) =>
      canvasElement.querySelector<HTMLButtonElement>(`[data-test="${test}"]`)?.click();
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(part(viewer, 'image-viewer-position')).toBeNull();

    press('loaded');
    await waitFor(() => expect(position()).toBe('1 of 2'));
    await userEvent.keyboard('{ArrowRight}');
    await waitFor(() => expect(viewer).toHaveAccessibleName('Image 2 of 3, PNG, 31 KB'));

    press('gone');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(args.onClose).toHaveBeenCalledTimes(1));
  },
};

/** The image taken away by its owner (another session opened): it closes without a `close`. */
export const TakenAway: Story = {
  args: Open.args,
  render: (args) => ({
    setup() {
      const index = shallowRef(args.index);
      return () =>
        h('div', [
          h(
            'button',
            {
              type: 'button',
              style: TOKEN_BUTTON,
              'data-test': 'take-away',
              onClick: () => (index.value = null),
            },
            'Take away',
          ),
          h(ImageViewer, { images: args.images, index: index.value, onClose: args.onClose }),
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
 * keyboard, and Escape or Close gives focus back to the thumbnail of the image shown, which the
 * arrow keys may have changed.
 */
export const WithThumbnails: Story = {
  render: () => ({
    setup() {
      const tiles = [
        shown('a', 'Image 1 of 2, PNG, 48 KB', picture(960, 540, 210)),
        shown('b', 'Image 2 of 2, PNG, 31 KB', picture(360, 720, 140)),
      ];
      const index = shallowRef<number | null>(null);
      let opener: HTMLElement | null = null;
      return () =>
        h('div', { style: { maxWidth: '560px' } }, [
          h(ImageTiles, {
            images: tiles,
            onOpen: (at: number, from: HTMLElement) => {
              opener = from;
              index.value = at;
            },
          }),
          h(ImageViewer, {
            images: tiles,
            index: index.value,
            'onUpdate:index': (to: number) => (index.value = to),
            onClose: () => {
              const shownTile =
                opener && index.value !== null ? imageTileAt(opener, index.value) : null;
              index.value = null;
              (shownTile ?? opener)?.focus();
            },
          }),
        ]);
    },
  }),
  play: async ({ canvasElement }) => {
    const [first, second] = canvasElement.querySelectorAll<HTMLButtonElement>(
      '[data-test="image-tile"]',
    );
    if (!first || !second) throw new Error('no tiles');
    const viewer = viewerIn(canvasElement);
    first.focus();
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(viewer.open).toBe(true));
    await expect(viewer).toHaveAccessibleName('Image 1 of 2, PNG, 48 KB');
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(first));

    // Its Close button closes it too.
    await userEvent.click(first);
    await waitFor(() => expect(viewer.open).toBe(true));
    const close = part(viewer, 'image-viewer-close');
    if (!close) throw new Error('no close button');
    await userEvent.click(close);
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(first));

    // Moved on to the second image, it gives focus to the second thumbnail.
    first.focus();
    await userEvent.keyboard('{Enter}');
    await waitFor(() => expect(viewer.open).toBe(true));
    await userEvent.keyboard('{ArrowRight}');
    await waitFor(() => expect(viewer).toHaveAccessibleName('Image 2 of 2, PNG, 31 KB'));
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(viewer.open).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(second));
  },
};
