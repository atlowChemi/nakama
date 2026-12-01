// PRD 06 AC-8: each status has its own dot shape, distinct with color taken away. Screenshots in
// real WebKit (`pnpm test:stories`), replacing the check that compared StatusDot.vue's declarations.
import '../../styles/index.css';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { page } from 'vitest/browser';
import { h } from 'vue';

import { type DisplayStatus, STATUS_APPEARANCE } from './status';
import StatusDot from './StatusDot.vue';

const DISPLAY: readonly DisplayStatus[] = ['needs_you', 'working', 'idle', 'unread', 'ended'];

let wrapper: VueWrapper | null = null;

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  delete document.documentElement.dataset['theme'];
});

/** A screenshot of a status's dot: large, in one color, in grayscale and not animating. */
async function grayscaleShot(display: DisplayStatus): Promise<string> {
  wrapper?.unmount();
  wrapper = mount(
    () =>
      h(
        'span',
        {
          'data-test': 'frame',
          style: {
            display: 'inline-flex',
            padding: '8px',
            filter: 'grayscale(1)',
            '--status-dot-size': '32px',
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
  // The PNG as base64: equal images are equal strings.
  return frame.screenshot({ save: false });
}

describe('status dot shapes', () => {
  it('cover every display status', () => {
    expect([...DISPLAY].toSorted()).toEqual(Object.keys(STATUS_APPEARANCE).toSorted());
  });

  for (const theme of ['light', 'dark'] as const) {
    it(`differ from each other in grayscale (${theme})`, async () => {
      document.documentElement.dataset['theme'] = theme;
      const shots = new Map<string, DisplayStatus[]>();
      for (const display of DISPLAY) {
        // oxlint-disable-next-line no-await-in-loop -- one dot on the page at a time
        const shot = await grayscaleShot(display);
        shots.set(shot, [...(shots.get(shot) ?? []), display]);
      }
      const alike = [...shots.values()].filter((group) => group.length > 1);

      expect(alike).toEqual([]);
      expect(shots.size).toBe(DISPLAY.length);
    });
  }
});
