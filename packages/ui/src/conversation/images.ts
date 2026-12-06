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
