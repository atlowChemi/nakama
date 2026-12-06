/** How an image in a message stands. */
export type ImageTileState =
  /** Its data is being read. */
  | 'loading'
  /** Shown: `src` holds it. */
  | 'shown'
  /** It could not be read: `note` says why. */
  | 'failed'
  /** It is not shown at all (a type or size the view does not show): `note` says why. */
  | 'not_shown';

/** One image of a message, as `ImageTiles` shows it. */
export interface ImageTile {
  /** Stable across updates. */
  readonly key: string;
  /** What it is, in words: its accessible name, and the larger view's caption. */
  readonly label: string;
  /** The image, as a `data:` URL, once `state` is `shown`; otherwise null. */
  readonly src: string | null;
  readonly state: ImageTileState;
  /** Why it is not shown, for `failed` and `not_shown`. */
  readonly note: string | null;
}

/** The text of a tile that shows no image. */
export function tileText(tile: ImageTile): string {
  if (tile.state === 'loading') return 'Loading image…';
  return tile.note ?? 'Image not shown';
}

/** Whether `tile` can be shown larger: only an image that shows as a thumbnail can. */
export function viewable(tile: ImageTile | undefined): boolean {
  return tile?.state === 'shown' && Boolean(tile.src);
}

/**
 * The image the larger view moves to from image `index` of a message's `images`, a step back
 * (`-1`) or on (`1`): the nearest one that can be shown that way. Null at either end: the view
 * stops there and never wraps round.
 */
export function stepImage(
  images: readonly ImageTile[],
  index: number,
  step: -1 | 1,
): number | null {
  for (let next = index + step; next >= 0 && next < images.length; next += step) {
    if (viewable(images[next])) return next;
  }
  return null;
}

/**
 * The thumbnail of image `index` among the same message's thumbnails as `tile` (one of
 * `ImageTiles`' buttons), or null when it has none: focus goes back there when the larger view
 * closes on another image than the one it opened on.
 */
export function imageTileAt(tile: HTMLElement, index: number): HTMLElement | null {
  const tiles = tile.closest('[data-image-tiles]');
  return tiles?.querySelector<HTMLElement>(`[data-image-index="${index}"]`) ?? null;
}
