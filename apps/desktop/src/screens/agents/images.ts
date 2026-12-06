/**
 * Images in a conversation (CNV-8): what each thumbnail says, and how an image's data becomes
 * something an `<img>` can show. Items carry where an image is, never its data; the data is read
 * with `conversation_image` when the image shows.
 */
import type { ImageTile } from '@nakama/ui/conversation/images';

import type {
  ConversationImageError,
  Image,
  ImageAt,
  ImageRefused,
  ImageType,
} from '../../bindings';

/** The largest image shown, in bytes: the backend's `MAX_IMAGE_BYTES`, which refuses larger. */
export const MAX_IMAGE_BYTES = 10 * 1024 * 1024;
/** The widest or tallest image shown, in pixels: the backend's `MAX_IMAGE_SIDE`. */
export const MAX_IMAGE_SIDE = 8_000;
/** The most pixels an image shown has: the backend's `MAX_IMAGE_PIXELS`. */
export const MAX_IMAGE_PIXELS = 40_000_000;

/** The image types the view shows, by name. Any other is never shown, nor named. */
const TYPE_NAMES: Readonly<Record<ImageType, string>> = {
  'image/png': 'PNG',
  'image/jpeg': 'JPEG',
  'image/gif': 'GIF',
  'image/webp': 'WebP',
};

/** Why an image is not shown, by what is wrong with it. */
export const IMAGE_NOTES = {
  type: 'Not shown: not a PNG, JPEG, GIF or WebP',
  encoding: 'Not shown: not given as image data',
  size: (bytes: number) =>
    `Not shown: ${sizeText(bytes)}, over the ${sizeText(MAX_IMAGE_BYTES)} limit`,
  contents: (type: ImageType | null | undefined) =>
    `Not shown: its data is not ${type ? `a ${TYPE_NAMES[type]}` : 'an image'}`,
  dimensions: (width: number | null | undefined, height: number | null | undefined) =>
    width != null && height != null
      ? `Not shown: ${pixels(width)} × ${pixels(height)} px, over the size limit`
      : 'Not shown: over the size limit',
  other: 'Not shown',
  gone: 'No longer in the transcript',
  unreadable: 'The transcript cannot be read',
  failed: 'Could not be read',
} as const;

/** A size in bytes, in words: "68 bytes", "48 KB", "1.4 MB". */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return bytes === 1 ? '1 byte' : `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  const megabytes = bytes / (1024 * 1024);
  return `${Number.isInteger(megabytes) ? megabytes : megabytes.toFixed(1)} MB`;
}

/** A count of pixels, grouped: "30,000". */
function pixels(count: number): string {
  return count.toLocaleString('en-US');
}

/** A stable key for the image at `at`, within one conversation. */
export function imageKey(at: ImageAt): string {
  return `${at.line_at}:${at.line_bytes}:${at.block}:${at.part ?? '-'}:${at.bytes}`;
}

/** What image `index` of `total` is, in words: "Image 1 of 2, PNG, 48 KB". */
export function imageLabel(image: Image, index: number, total: number): string {
  const parts = [`Image ${index + 1} of ${total}`];
  if (image.media_type) parts.push(TYPE_NAMES[image.media_type]);
  if (image.bytes > 0) parts.push(sizeText(image.bytes));
  return parts.join(', ');
}

/** Why `image` is not shown, when it has no place to read it from. */
export function notShownNote(image: Image): string {
  const refused: ImageRefused | null | undefined = image.refused;
  if (refused === 'type' || (!refused && !image.media_type)) return IMAGE_NOTES.type;
  if (refused === 'encoding') return IMAGE_NOTES.encoding;
  if (refused === 'size' || (!refused && image.bytes > MAX_IMAGE_BYTES)) {
    return IMAGE_NOTES.size(image.bytes);
  }
  if (refused === 'contents') return IMAGE_NOTES.contents(image.media_type);
  if (refused === 'dimensions') return IMAGE_NOTES.dimensions(image.width, image.height);
  return IMAGE_NOTES.other;
}

/** Whether `cause` is `conversation_image`'s error. */
export function isImageError(cause: unknown): cause is ConversationImageError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    typeof cause.kind === 'string' &&
    Object.hasOwn(ERROR_NOTES, cause.kind)
  );
}

/** Why an image could not be read, by the command's error. */
const ERROR_NOTES: Readonly<Record<ConversationImageError['kind'], string>> = {
  gone: IMAGE_NOTES.gone,
  not_shown: IMAGE_NOTES.other,
  unreadable: IMAGE_NOTES.unreadable,
  no_transcript: IMAGE_NOTES.unreadable,
  unavailable: IMAGE_NOTES.failed,
  storage: IMAGE_NOTES.failed,
  no_session: IMAGE_NOTES.failed,
  not_main_window: IMAGE_NOTES.failed,
};

/** Why an image could not be read, in words. */
export function imageErrorText(cause: unknown): string {
  return isImageError(cause) ? ERROR_NOTES[cause.kind] : IMAGE_NOTES.failed;
}

/** The base64 alphabet with padding: all a `data:` URL may hold from the backend. */
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

/**
 * `data` as a `data:` URL, which the app's CSP allows for images. Null unless its type is one the
 * view shows and its data is plain base64, so nothing else can reach an `<img>`'s `src`.
 */
export function dataUrl(data: {
  readonly media_type: string;
  readonly base64: string;
}): string | null {
  // Own keys only: `in` would let `constructor` through.
  if (!Object.hasOwn(TYPE_NAMES, data.media_type)) return null;
  if (data.base64.length % 4 !== 0 || !BASE64.test(data.base64)) return null;
  return `data:${data.media_type};base64,${data.base64}`;
}

/** How a read of one image stands. */
export type ImageRead =
  | { readonly state: 'loading' }
  | { readonly state: 'shown'; readonly src: string }
  | { readonly state: 'failed'; readonly note: string };

/** The tiles for `images`, with each one's read when it has one (keyed by `imageKey`). */
export function imageTiles(
  images: readonly Image[],
  reads: ReadonlyMap<string, ImageRead>,
): ImageTile[] {
  return images.map((image, index) => {
    const label = imageLabel(image, index, images.length);
    if (!image.at) {
      return {
        key: `none-${index}`,
        label,
        src: null,
        state: 'not_shown',
        note: notShownNote(image),
      };
    }
    const key = imageKey(image.at);
    const read = reads.get(key) ?? { state: 'loading' };
    if (read.state === 'shown') return { key, label, src: read.src, state: 'shown', note: null };
    if (read.state === 'failed') {
      return { key, label, src: null, state: 'failed', note: read.note };
    }
    return { key, label, src: null, state: 'loading', note: null };
  });
}
