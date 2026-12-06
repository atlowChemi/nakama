import { imageTileAt, type ImageTile, viewable } from '@nakama/ui/conversation/images';
import {
  type ComputedRef,
  computed,
  inject,
  type InjectionKey,
  onScopeDispose,
  provide,
  type Ref,
  type ShallowRef,
  shallowRef,
  watch,
} from 'vue';

import { commands, type Image, type ImageAt, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import {
  dataUrl,
  IMAGE_NOTES,
  imageErrorText,
  imageKey,
  type ImageRead,
  imageTiles,
} from './images';

/** Reads one image of the open conversation, as a `data:` URL. */
type ReadImage = (at: ImageAt) => Promise<string>;

/** What the items of a conversation view read their images through. */
interface ConversationImages {
  readonly read: ReadImage;
  /** Goes up each time what was read is forgotten: each item reads its images again. */
  readonly generation: Readonly<Ref<number>>;
}

const IMAGES: InjectionKey<ConversationImages> = Symbol('conversation-images');

/**
 * How much image data is kept read, in characters of `data:` URL (a byte each in memory, at
 * least): 96 MB, the most recently asked first. Up to seven of the largest images shown, or
 * hundreds of screenshots.
 */
export const KEPT_CHARACTERS = 96 * 1024 * 1024;

/** The length of the `data:` URL of an image of `bytes` bytes, as base64. */
export function urlLength(bytes: number): number {
  return 'data:image/jpeg;base64,'.length + Math.ceil(bytes / 3) * 4;
}

/** What the view does with what it read. */
export interface ImageCache {
  /** Forget every image read, as the transcript was rewritten: each item reads again. */
  forget(): void;
}

/**
 * Gives the open `session`'s conversation items a way to read their images (CNV-8). Each image is
 * read once, when an item showing it asks, and kept up to {@link KEPT_CHARACTERS}, so an item
 * scrolled out of the feed and back reads nothing again. What is kept is forgotten when another
 * session opens, and when the caller says (`forget`) the transcript was rewritten. Call it in the
 * conversation view's setup.
 */
export function provideConversationImages(
  session: Readonly<Ref<SessionSummary | null>>,
): ImageCache {
  /** Reads by image, oldest asked first, with the length of each one's URL. */
  const kept = new Map<string, { read: Promise<string>; size: number }>();
  let total = 0;
  const generation = shallowRef(0);

  function drop(key: string): void {
    const found = kept.get(key);
    if (!found) return;
    kept.delete(key);
    total -= found.size;
  }

  function forget(): void {
    kept.clear();
    total = 0;
    generation.value += 1;
  }

  watch(() => (session.value ? sessionId(session.value.key) : null), forget);

  function read(at: ImageAt): Promise<string> {
    const target = session.value;
    if (!target) return Promise.reject(new Error('no session'));
    const key = `${sessionId(target.key)}|${imageKey(at)}`;
    const found = kept.get(key);
    if (found) {
      kept.delete(key);
      kept.set(key, found);
      return found.read;
    }
    const reading = commands.conversationImage(target.key, null, at).then((data) => {
      const src = dataUrl(data);
      if (src === null) throw new Error('not an image the view shows');
      return src;
    });
    const entry = { read: reading, size: urlLength(at.bytes) };
    kept.set(key, entry);
    total += entry.size;
    // A failed read is not kept: the next ask tries again.
    reading.catch(() => {
      if (kept.get(key) === entry) drop(key);
    });
    // The oldest go first, but never the one just asked for.
    for (const old of kept.keys()) {
      if (total <= KEPT_CHARACTERS || old === key) break;
      drop(old);
    }
    return reading;
  }

  provide(IMAGES, { read, generation });
  return { forget };
}

/**
 * The tiles for an item's `images`, reading each image that can be shown as soon as the item
 * shows it. Outside a conversation view, nothing is read and each such image says so.
 */
export function useImageTiles(images: () => readonly Image[]): ComputedRef<ImageTile[]> {
  const provided = inject(IMAGES, null);
  const reads = shallowRef<ReadonlyMap<string, ImageRead>>(new Map());
  let live = true;
  onScopeDispose(() => {
    live = false;
  });

  /** The reads under way belong to this generation; an older one's answer is dropped. */
  let current = provided?.generation.value ?? 0;

  function settle(key: string, value: ImageRead, of: number): void {
    if (!live || of !== current) return;
    reads.value = new Map(reads.value).set(key, value);
  }

  async function load(reader: ReadImage, at: ImageAt, key: string, of: number): Promise<void> {
    try {
      settle(key, { state: 'shown', src: await reader(at) }, of);
    } catch (cause) {
      settle(key, { state: 'failed', note: imageErrorText(cause) }, of);
    }
  }

  watch(
    () =>
      [
        images().flatMap((image) => (image.at ? [image.at] : [])),
        provided?.generation.value ?? 0,
      ] as const,
    ([places, generation]) => {
      if (generation !== current) {
        current = generation;
        reads.value = new Map();
      }
      for (const at of places) {
        const key = imageKey(at);
        if (reads.value.has(key)) continue;
        if (!provided) {
          settle(key, { state: 'failed', note: IMAGE_NOTES.failed }, current);
          continue;
        }
        settle(key, { state: 'loading' }, current);
        void load(provided.read, at, key, current);
      }
    },
    { immediate: true },
  );

  return computed(() => imageTiles(images(), reads.value));
}

/**
 * Shows image `index` of a message's images larger, opened from its thumbnail `opener`. `tiles`
 * gives that message's images as they are now, so the view follows them while it is open.
 */
type OpenImage = (tiles: () => readonly ImageTile[], index: number, opener: HTMLElement) => void;

const OPEN_IMAGE: InjectionKey<OpenImage> = Symbol('open-image');

/** The one larger view of a conversation's images. */
export interface ImageViewing {
  /** The images of the message the view was opened from, as they are now; empty while closed. */
  readonly images: Readonly<Ref<readonly ImageTile[]>>;
  /** Which of `images` is shown larger; null while the view is closed. */
  readonly index: Readonly<ShallowRef<number | null>>;
  /** The reader moved to image `index` of the same message. */
  show(index: number): void;
  /**
   * The view closed, by the reader or as its image went: focus goes back to the thumbnail of the
   * image shown.
   */
  closed(): void;
}

/**
 * The conversation view's one larger view of an image (CNV-8), for an `ImageViewer` outside the
 * feed: a row the feed drops, or a reset, leaves it open. Its items open it (`useOpenImage`) on
 * one of a message's images, and the reader can move among that message's images, which it
 * follows while open: an image that finishes loading can be moved to, and the view closes when
 * the one shown goes. Closed, it gives focus back to the thumbnail of the image shown when that
 * is still in the page, else to the one it was opened from, else to `fallback` (the feed). It
 * closes when another session opens. Call it in the view's setup.
 */
export function provideImageViewer(
  session: Readonly<Ref<SessionSummary | null>>,
  fallback: () => HTMLElement | null,
): ImageViewing {
  const source = shallowRef<(() => readonly ImageTile[]) | null>(null);
  const images = computed<readonly ImageTile[]>(() => source.value?.() ?? []);
  const index = shallowRef<number | null>(null);
  /** The shown image's key, to follow it if the message's images change around it. */
  let shownKey: string | null = null;
  let opener: HTMLElement | null = null;

  provide(OPEN_IMAGE, (tiles, at, from) => {
    const tile = tiles()[at];
    if (!tile || !viewable(tile)) return;
    opener = from;
    shownKey = tile.key;
    source.value = tiles;
    index.value = at;
  });

  // The message's images changed while shown: follow the one shown if it moved. If it is gone,
  // or no longer shows, the viewer closes and says so (`closed`).
  watch(images, (tiles) => {
    if (index.value === null || tiles[index.value]?.key === shownKey) return;
    const moved = tiles.findIndex((tile) => tile.key === shownKey);
    if (moved >= 0) index.value = moved;
  });

  function reset(): void {
    index.value = null;
    source.value = null;
    shownKey = null;
    opener = null;
  }

  // Another session opened: its thumbnails are gone, so focus goes to its feed.
  watch(
    () => (session.value ? sessionId(session.value.key) : null),
    () => {
      if (index.value === null) return;
      reset();
      fallback()?.focus();
    },
    { flush: 'post' },
  );

  function show(at: number): void {
    const tile = images.value[at];
    if (index.value === null || !tile || !viewable(tile)) return;
    shownKey = tile.key;
    index.value = at;
  }

  function closed(): void {
    const shownTile = opener && index.value !== null ? imageTileAt(opener, index.value) : null;
    const back = shownTile?.isConnected ? shownTile : opener?.isConnected ? opener : fallback();
    reset();
    back?.focus();
  }

  return { images, index, show, closed };
}

/** Opens an image in the conversation view's larger view; null outside a conversation view. */
export function useOpenImage(): OpenImage | null {
  return inject(OPEN_IMAGE, null);
}
