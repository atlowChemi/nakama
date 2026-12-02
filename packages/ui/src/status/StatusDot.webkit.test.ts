// PRD 06 AC-8: each status has its own dot shape, distinct with color taken away. Screenshots in
// real WebKit (`pnpm test:stories`), compared pixel by pixel.
import '@nakama/ui/styles/index.css';
import { diff } from '@blazediff/core';
import type { Theme } from '@nakama/ui/styles/theme';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { page } from 'vitest/browser';
import { h } from 'vue';

import { type DisplayStatus, STATUS_APPEARANCE } from './status';
import StatusDot from './StatusDot.vue';

const DISPLAY: readonly DisplayStatus[] = ['needs_you', 'working', 'idle', 'unread', 'ended'];

/** The dot's size and the square it is drawn in, in CSS pixels. */
const DOT_PX = 32;
const FRAME_PX = 48;

/**
 * The fewest pixels two shapes must differ by, of 48 x 48. The closest pair when this was written,
 * Working and Idle (a ring with and without its gap, which also differ in width), was about 60 px
 * apart; most pairs are 500 or more. Anti-aliasing is left out of the count (blazediff's default).
 */
const MIN_DIFFERENT_PX = 40;

/** Generous: five screenshots under a loaded CI runner took 10 to 16 s. */
const SHOT_TIMEOUT_MS = 30_000;

let wrapper: VueWrapper | null = null;

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  delete document.documentElement.dataset['theme'];
});

/** A PNG (base64) as RGBA pixels. */
async function pixels(png: string): Promise<ImageData> {
  const bytes = Uint8Array.from(atob(png), (char) => char.charCodeAt(0));
  const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const context = canvas.getContext('2d');
  if (!context) throw new Error('no 2D canvas');
  context.drawImage(bitmap, 0, 0);
  return context.getImageData(0, 0, bitmap.width, bitmap.height);
}

/** A status's dot, large, in one color, in grayscale and not animating, as pixels. */
async function grayscaleShot(display: DisplayStatus, theme: Theme): Promise<ImageData> {
  document.documentElement.dataset['theme'] = theme;
  wrapper = mount(
    () =>
      h(
        'span',
        {
          'data-test': 'frame',
          style: {
            display: 'inline-flex',
            alignItems: 'center',
            justifyContent: 'center',
            width: `${FRAME_PX}px`,
            height: `${FRAME_PX}px`,
            filter: 'grayscale(1)',
            '--status-dot-size': `${DOT_PX}px`,
          },
        },
        [
          h(StatusDot, {
            status: display === 'unread' ? 'idle' : display,
            unread: display === 'unread',
            // One color for every status, so only the shape can tell them apart (the tones also
            // differ in lightness, which grayscale keeps). The spinner's frame would depend on
            // timing; stopped, its ring is still its shape.
            style: { color: 'var(--color-text)', animation: 'none' },
          }),
        ],
      ),
    { attachTo: document.body },
  );
  const frame = page.elementLocator(wrapper.get('[data-test="frame"]').element);
  return pixels(await frame.screenshot({ save: false }));
}

describe('status dot shapes', () => {
  it('cover every display status', () => {
    expect([...DISPLAY].toSorted()).toEqual(Object.keys(STATUS_APPEARANCE).toSorted());
  });

  for (const theme of ['light', 'dark'] as const) {
    describe(`in the ${theme} theme`, () => {
      const shots = new Map<DisplayStatus, ImageData>();

      for (const display of DISPLAY) {
        it(
          `draws ${display}`,
          async () => {
            const shot = await grayscaleShot(display, theme);
            expect([shot.width, shot.height]).toEqual([FRAME_PX, FRAME_PX]);
            shots.set(display, shot);
          },
          SHOT_TIMEOUT_MS,
        );
      }

      it(`differ from each other in grayscale by at least ${MIN_DIFFERENT_PX} px`, () => {
        expect([...shots.keys()]).toEqual(DISPLAY);
        const alike: string[] = [];
        DISPLAY.forEach((a, index) => {
          const one = shots.get(a);
          if (!one) return;
          for (const b of DISPLAY.slice(index + 1)) {
            const other = shots.get(b);
            if (!other) continue;
            const different = diff(one.data, other.data, undefined, one.width, one.height);
            if (different < MIN_DIFFERENT_PX) alike.push(`${a} and ${b}: ${different} px apart`);
          }
        });

        expect(alike).toEqual([]);
      });
    });
  }
});
