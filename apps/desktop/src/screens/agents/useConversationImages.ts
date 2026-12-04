import type { ImageTile } from '@nakama/ui/conversation/images';
import {
  type ComputedRef,
  computed,
  inject,
  type InjectionKey,
  onScopeDispose,
  provide,
  type Ref,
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

const READ_IMAGE: InjectionKey<ReadImage> = Symbol('read-image');

/** How many images are kept read, across the conversation's items: the most recently asked. */
const KEPT = 32;

/**
 * Gives the open `session`'s conversation items a way to read their images (CNV-8). Each image is
 * read once, when an item showing it asks, and the last {@link KEPT} are kept, so an item scrolled
 * out of the feed and back reads nothing again. They are dropped when another session opens.
 * Call it in the conversation view's setup.
 */
export function provideConversationImages(session: Readonly<Ref<SessionSummary | null>>): void {
  /** Reads by image, oldest asked first. */
  const kept = new Map<string, Promise<string>>();
  watch(
    () => (session.value ? sessionId(session.value.key) : null),
    () => {
      kept.clear();
    },
  );
  provide(READ_IMAGE, (at) => {
    const target = session.value;
    if (!target) return Promise.reject(new Error('no session'));
    const key = `${sessionId(target.key)}|${imageKey(at)}`;
    const found = kept.get(key);
    if (found) {
      kept.delete(key);
      kept.set(key, found);
      return found;
    }
    const read = commands.conversationImage(target.key, null, at).then((data) => {
      const src = dataUrl(data);
      if (src === null) throw new Error('not an image the view shows');
      return src;
    });
    kept.set(key, read);
    // A failed read is not kept: the next ask tries again.
    read.catch(() => {
      if (kept.get(key) === read) kept.delete(key);
    });
    for (const old of kept.keys()) {
      if (kept.size <= KEPT) break;
      kept.delete(old);
    }
    return read;
  });
}

/**
 * The tiles for an item's `images`, reading each image that can be shown as soon as the item
 * shows it. Outside a conversation view, nothing is read and each such image says so.
 */
export function useImageTiles(images: () => readonly Image[]): ComputedRef<ImageTile[]> {
  const read = inject(READ_IMAGE, null);
  const reads = shallowRef<ReadonlyMap<string, ImageRead>>(new Map());
  let live = true;
  onScopeDispose(() => {
    live = false;
  });

  function settle(key: string, value: ImageRead): void {
    if (!live) return;
    reads.value = new Map(reads.value).set(key, value);
  }

  async function load(reader: ReadImage, at: ImageAt, key: string): Promise<void> {
    try {
      settle(key, { state: 'shown', src: await reader(at) });
    } catch (cause) {
      settle(key, { state: 'failed', note: imageErrorText(cause) });
    }
  }

  watch(
    () => images().flatMap((image) => (image.at ? [image.at] : [])),
    (places) => {
      for (const at of places) {
        const key = imageKey(at);
        if (reads.value.has(key)) continue;
        if (!read) {
          settle(key, { state: 'failed', note: IMAGE_NOTES.failed });
          continue;
        }
        settle(key, { state: 'loading' });
        void load(read, at, key);
      }
    },
    { immediate: true },
  );

  return computed(() => imageTiles(images(), reads.value));
}
