import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent } from 'storybook/test';
import { h, ref } from 'vue';

import PinButton from './PinButton.vue';

function button(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('[data-test="pin-button"]');
  if (!found) throw new Error('no pin button');
  return found;
}

/** Its accessible name: the tooltip it points to with aria-labelledby. */
function nameOf(element: HTMLElement): string {
  const id = element.getAttribute('aria-labelledby');
  return id ? (element.ownerDocument.getElementById(id)?.textContent ?? '') : '';
}

/**
 * Pins or unpins something, such as a project card. An icon button, named by its tooltip with
 * what it does ("Pin alpha", "Unpin alpha"); the pin is filled while pinned.
 */
const meta = {
  title: 'Components/Buttons/PinButton',
  component: PinButton,
  args: { pinned: false, label: 'Pin alpha', onToggle: fn() },
} satisfies Meta<typeof PinButton>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Unpinned: Story = {
  play: async ({ canvasElement, args }) => {
    const pin = button(canvasElement);
    await expect(nameOf(pin)).toBe('Pin alpha');
    // Drawn 36 px square, as the design's buttons; the 44 px hit area is checked after every story.
    const { width, height } = pin.getBoundingClientRect();
    await expect([width, height]).toEqual([36, 36]);
    await userEvent.click(pin);
    await expect(args.onToggle).toHaveBeenCalledOnce();
  },
};

export const Pinned: Story = { args: { pinned: true, label: 'Unpin alpha' } };

/** Toggled from the keyboard: it is a real button, reached with Tab, pressed with Space. */
export const Keyboard: Story = {
  render: () => ({
    setup() {
      const pinned = ref(false);
      return () =>
        h(PinButton, {
          pinned: pinned.value,
          label: pinned.value ? 'Unpin alpha' : 'Pin alpha',
          onToggle: () => {
            pinned.value = !pinned.value;
          },
        });
    },
  }),
  play: async ({ canvasElement }) => {
    await userEvent.tab();
    const pin = button(canvasElement);
    await expect(pin).toHaveFocus();
    await userEvent.keyboard(' ');
    await expect(nameOf(pin)).toBe('Unpin alpha');
  },
};
