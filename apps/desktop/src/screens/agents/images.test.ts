import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { defineComponent, h, type PropType, ref, type Ref } from 'vue';

import type { Image, ImageData, SessionSummary } from '../../bindings';
import { summary } from '../home/fixtures';
import {
  DISGUISED,
  HOSTILE_TYPE,
  HUGE,
  OVERSIZED,
  PASTED,
  PASTED_GONE,
  PICTURE_PNG,
  SCREENSHOT,
} from './conversationFixtures';
import {
  dataUrl,
  imageErrorText,
  imageKey,
  imageLabel,
  imageTiles,
  MAX_IMAGE_BYTES,
  notShownNote,
  sizeText,
} from './images';
import {
  type ImageCache,
  KEPT_CHARACTERS,
  provideConversationImages,
  urlLength,
  useImageTiles,
} from './useConversationImages';

const PNG: ImageData = { media_type: 'image/png', base64: PICTURE_PNG };

/** `conversation_image`'s answer by default: the PNG. */
function answerPng(): unknown {
  return PNG;
}

/** A shown PNG of `bytes` bytes, at line `line`. */
function pngAt(line: number, bytes: number): Image {
  return {
    media_type: 'image/png',
    bytes,
    at: { line_at: line * 1000, line_bytes: 900, block: 1, bytes },
  };
}

describe('image words', () => {
  it('sizes in bytes, KB and MB', () => {
    expect(sizeText(1)).toBe('1 byte');
    expect(sizeText(292)).toBe('292 bytes');
    expect(sizeText(48_000)).toBe('47 KB');
    expect(sizeText(MAX_IMAGE_BYTES)).toBe('10 MB');
    expect(sizeText(1.5 * 1024 * 1024)).toBe('1.5 MB');
  });

  it('labels an image by its place in the message, type and size', () => {
    expect(imageLabel(PASTED, 0, 2)).toBe('Image 1 of 2, PNG, 292 bytes');
    expect(imageLabel(HOSTILE_TYPE, 1, 2)).toBe('Image 2 of 2, 1 KB');
    expect(imageLabel({ bytes: 0 }, 0, 1)).toBe('Image 1 of 1');
  });

  it('says why an image is not shown', () => {
    expect(notShownNote(HOSTILE_TYPE)).toBe('Not shown: not a PNG, JPEG, GIF or WebP');
    expect(notShownNote(OVERSIZED)).toBe('Not shown: 14 MB, over the 10 MB limit');
    expect(notShownNote(DISGUISED)).toBe('Not shown: its data is not a PNG');
    expect(notShownNote(HUGE)).toBe('Not shown: 30,000 × 30,000 px, over the size limit');
    expect(notShownNote({ bytes: 10, refused: 'encoding' })).toBe(
      'Not shown: not given as image data',
    );
    expect(notShownNote({ bytes: 10, refused: 'contents' })).toBe(
      'Not shown: its data is not an image',
    );
    expect(notShownNote({ bytes: 10, refused: 'dimensions' })).toBe(
      'Not shown: over the size limit',
    );
    expect(notShownNote({ media_type: 'image/png', bytes: 10 })).toBe('Not shown');
  });

  it('words the command errors', () => {
    expect(imageErrorText({ kind: 'gone' })).toBe('No longer in the transcript');
    expect(imageErrorText({ kind: 'unreadable' })).toBe('The transcript cannot be read');
    expect(imageErrorText({ kind: 'not_shown' })).toBe('Not shown');
    expect(imageErrorText({ kind: 'not_main_window' })).toBe('Could not be read');
    expect(imageErrorText(new Error('boom'))).toBe('Could not be read');
  });

  it('keys an image by its place and size', () => {
    expect(imageKey(SCREENSHOT.at!)).toBe('3000:900:0:1:292');
    expect(imageKey(PASTED.at!)).toBe('1000:900:1:-:292');
    // Another image at the same place is another image.
    expect(imageKey({ ...PASTED.at!, bytes: 295 })).not.toBe(imageKey(PASTED.at!));
  });
});

describe('data URLs', () => {
  it('are made for the four types and plain base64 only', () => {
    expect(dataUrl(PNG)).toBe(`data:image/png;base64,${PICTURE_PNG}`);
    for (const media_type of ['image/jpeg', 'image/gif', 'image/webp'] as const) {
      expect(dataUrl({ media_type, base64: 'AAAA' })).toBe(`data:${media_type};base64,AAAA`);
    }
  });

  it('refuse a hostile type or data', () => {
    const hostile = [
      { media_type: 'image/svg+xml', base64: 'AAAA' },
      { media_type: 'text/html', base64: 'AAAA' },
      { media_type: 'constructor', base64: 'AAAA' },
      { media_type: '__proto__', base64: 'AAAA' },
      { media_type: 'image/png', base64: 'AAAA"><script>' },
      { media_type: 'image/png', base64: 'AA AA' },
      { media_type: 'image/png', base64: 'AAA' },
      { media_type: 'image/png', base64: '' },
      { media_type: 'image/png', base64: 'AAAA,javascript:alert(1)' },
    ];
    expect(hostile.map((data) => dataUrl(data))).toEqual(hostile.map(() => null));
  });
});

describe('image tiles', () => {
  it('show each read as it stands', () => {
    const reads = new Map([
      [imageKey(PASTED.at!), { state: 'shown', src: 'data:image/png;base64,AAAA' } as const],
      [imageKey(PASTED_GONE.at!), { state: 'failed', note: 'gone' } as const],
    ]);
    const tiles = imageTiles([PASTED, PASTED_GONE, SCREENSHOT, HOSTILE_TYPE, OVERSIZED], reads);
    expect(tiles.map((tile) => tile.state)).toEqual([
      'shown',
      'failed',
      'loading',
      'not_shown',
      'not_shown',
    ]);
    expect(tiles[0]?.src).toBe('data:image/png;base64,AAAA');
    expect(tiles[3]?.src).toBeNull();
    expect(tiles[4]?.note).toBe('Not shown: 14 MB, over the 10 MB limit');
  });
});

describe('reading images', () => {
  let reads: unknown[] = [];
  let answer: (at: unknown) => unknown = answerPng;

  beforeEach(() => {
    reads = [];
    answer = answerPng;
    mockIPC((cmd, args) => {
      if (cmd !== 'conversation_image') throw new Error(`unexpected ${cmd}`);
      const at = typeof args === 'object' && args !== null && 'at' in args ? args.at : null;
      reads.push(at);
      return answer(at);
    });
  });

  afterEach(() => {
    clearMocks();
  });

  const Tiles = defineComponent({
    props: { images: { type: Array as PropType<Image[]>, required: true } },
    setup(props) {
      const tiles = useImageTiles(() => props.images);
      return () =>
        h(
          'ul',
          tiles.value.map((tile) =>
            h('li', { 'data-state': tile.state }, tile.src ?? tile.note ?? ''),
          ),
        );
    },
  });

  /** What the last view mounted keeps. */
  let cache: ImageCache | null = null;

  function view(images: Ref<Image[]>, show: Ref<boolean>, session: Ref<SessionSummary | null>) {
    return mount(
      defineComponent({
        setup() {
          cache = provideConversationImages(session);
          return () => (show.value ? h(Tiles, { images: images.value }) : null);
        },
      }),
    );
  }

  it('reads each image once, when it shows, and keeps it', async () => {
    const images = ref<Image[]>([PASTED, HOSTILE_TYPE]);
    const show = ref(true);
    const wrapper = view(images, show, ref(summary('s1')));
    await flushPromises();
    expect(reads).toEqual([PASTED.at]);
    expect(wrapper.findAll('li').map((li) => li.attributes('data-state'))).toEqual([
      'shown',
      'not_shown',
    ]);
    expect(wrapper.find('li').text()).toBe(`data:image/png;base64,${PICTURE_PNG}`);

    // Scrolled out of the feed and back: nothing is read again.
    show.value = false;
    await flushPromises();
    show.value = true;
    await flushPromises();
    expect(reads).toHaveLength(1);
    wrapper.unmount();
  });

  it('says why an image could not be read, and tries again next time', async () => {
    answer = () => {
      // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
      throw { kind: 'gone' };
    };
    const images = ref<Image[]>([PASTED_GONE]);
    const show = ref(true);
    const wrapper = view(images, show, ref(summary('s1')));
    await flushPromises();
    expect(wrapper.find('li').attributes('data-state')).toBe('failed');
    expect(wrapper.find('li').text()).toBe('No longer in the transcript');

    show.value = false;
    await flushPromises();
    show.value = true;
    await flushPromises();
    expect(reads).toHaveLength(2);
    wrapper.unmount();
  });

  it('shows nothing the backend hands back that is not an image it shows', async () => {
    answer = () => ({ media_type: 'image/svg+xml', base64: 'PHN2Zz4=' });
    const wrapper = view(ref<Image[]>([PASTED]), ref(true), ref(summary('s1')));
    await flushPromises();
    expect(wrapper.find('li').attributes('data-state')).toBe('failed');
    expect(wrapper.html()).not.toContain('data:');
    wrapper.unmount();
  });

  it('reads nothing for an item outside a conversation view', async () => {
    const wrapper = mount(Tiles, { props: { images: [PASTED] } });
    await flushPromises();
    expect(reads).toEqual([]);
    expect(wrapper.find('li').attributes('data-state')).toBe('failed');
    wrapper.unmount();
  });

  it('reads again for another session', async () => {
    const session = ref<SessionSummary | null>(summary('s1'));
    const show = ref(true);
    const wrapper = view(ref<Image[]>([PASTED]), show, session);
    await flushPromises();
    show.value = false;
    session.value = summary('s2');
    await flushPromises();
    show.value = true;
    await flushPromises();
    expect(reads).toHaveLength(2);
    wrapper.unmount();
  });
  it('keeps images up to a size, dropping the least recently asked', async () => {
    const largest = MAX_IMAGE_BYTES;
    const fit = Math.floor(KEPT_CHARACTERS / urlLength(largest));
    expect(fit).toBe(7);
    const all = Array.from({ length: fit + 2 }, (_, line) => pngAt(line, largest));
    const images = ref<Image[]>(all);
    const show = ref(true);
    const wrapper = view(images, show, ref(summary('s1')));
    await flushPromises();
    expect(reads).toHaveLength(fit + 2);

    async function showAgain(only: Image): Promise<void> {
      show.value = false;
      await flushPromises();
      images.value = [only];
      show.value = true;
      await flushPromises();
    }
    // The most recent are kept; the first two were dropped for them.
    await showAgain(all.at(-1)!);
    await showAgain(all[2]!);
    expect(reads).toHaveLength(fit + 2);
    await showAgain(all[0]!);
    expect(reads).toHaveLength(fit + 3);

    // Small screenshots are kept by the hundred.
    reads = [];
    const small = Array.from({ length: 300 }, (_, line) => pngAt(100 + line, 50_000));
    images.value = small;
    await flushPromises();
    await showAgain(small[0]!);
    expect(reads).toHaveLength(300);
    wrapper.unmount();
  });

  it('reads again what it was told to forget, and drops answers for what it forgot', async () => {
    /** The first read's answer, given later. */
    const first: { answer?: (data: unknown) => void } = {};
    answer = () =>
      new Promise((resolve) => {
        first.answer = resolve;
      });
    const wrapper = view(ref<Image[]>([PASTED]), ref(true), ref(summary('s1')));
    await flushPromises();
    expect(reads).toHaveLength(1);

    // The transcript was rewritten while the first read was under way.
    answer = answerPng;
    cache?.forget();
    await flushPromises();
    expect(reads).toHaveLength(2);
    expect(wrapper.find('li').text()).toBe(`data:image/png;base64,${PICTURE_PNG}`);
    // The first read's answer comes late, for the image that was there before: it is dropped.
    first.answer?.({ media_type: 'image/gif', base64: 'R0lGODlh' });
    await flushPromises();
    expect(wrapper.find('li').text()).toBe(`data:image/png;base64,${PICTURE_PNG}`);
    wrapper.unmount();
  });
});
