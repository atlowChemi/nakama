import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h, nextTick } from 'vue';

import { fakeTooltipTimers, hover, openTooltipText, unhover } from '../test-utils/tooltip';
import { resetTooltips } from './controller';
import Tooltip from './Tooltip.vue';
import type { TooltipPlacement, TooltipSlotProps } from './useTooltip';

// Where the tooltip lands is the engine's work (CSS anchor positioning, in Tooltip.vue's styles),
// checked in real WebKit by Tooltip.stories.ts. This checks what useTooltip sets for it.

let wrapper: VueWrapper | null = null;

/** Icon buttons with tooltips, in a landmark; returns the buttons in order. */
async function render(
  items: readonly { readonly text: string; readonly placement?: TooltipPlacement }[],
): Promise<HTMLButtonElement[]> {
  const Harness = defineComponent({
    setup: () => () =>
      h(
        'main',
        items.map((item) =>
          h(
            Tooltip,
            { text: item.text, mode: 'label', placement: item.placement },
            {
              default: (tip: TooltipSlotProps) =>
                h('button', { ref: tip.trigger, ...tip.attrs, type: 'button' }),
            },
          ),
        ),
      ),
  });
  wrapper = mount(Harness, { attachTo: document.body });
  await nextTick();
  await nextTick();
  return [...document.querySelectorAll('button')];
}

/** The tooltip `button` is labelled by. */
function tooltipOf(button: HTMLElement): HTMLElement {
  const id = button.getAttribute('aria-labelledby') ?? '';
  const tip = document.getElementById(id);
  if (!tip) throw new Error('the button has no tooltip');
  return tip;
}

describe('tooltip anchoring', () => {
  beforeEach(() => {
    fakeTooltipTimers();
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    vi.useRealTimers();
  });

  it('anchors the open tooltip to its trigger, on the side asked for', async () => {
    const [button] = await render([{ text: 'Usage', placement: 'right' }]);
    if (!button) throw new Error('no button');
    hover(button);
    expect(openTooltipText()).toBe('Usage');

    const tip = tooltipOf(button);
    const name = button.style.getPropertyValue('anchor-name');
    expect(name).toMatch(/^--\S+$/);
    expect(tip.style.getPropertyValue('position-anchor')).toBe(name);
    expect(tip.dataset['placement']).toBe('right');
    expect(tip.getAttribute('popover')).toBe('manual');
  });

  it('opens on top unless asked otherwise', async () => {
    const [button] = await render([{ text: 'Usage' }]);
    if (!button) throw new Error('no button');
    hover(button);
    expect(tooltipOf(button).dataset['placement']).toBe('top');
  });

  it('gives every tooltip an anchor name of its own', async () => {
    const buttons = await render([{ text: 'Home' }, { text: 'Sessions' }, { text: 'Settings' }]);
    const names = buttons.map((button) => {
      hover(button);
      const name = tooltipOf(button).style.getPropertyValue('position-anchor');
      unhover(button);
      return name;
    });
    expect(names.every((name) => name.startsWith('--'))).toBe(true);
    expect(new Set(names).size).toBe(buttons.length);
  });

  it('takes the anchor name off the trigger when the tooltip closes', async () => {
    const [button] = await render([{ text: 'Usage' }]);
    if (!button) throw new Error('no button');
    hover(button);
    expect(button.style.getPropertyValue('anchor-name')).not.toBe('');

    unhover(button);
    expect(openTooltipText()).toBeNull();
    expect(button.style.getPropertyValue('anchor-name')).toBe('');
  });

  it('takes the anchor name off the trigger when it unmounts while open', async () => {
    const [button] = await render([{ text: 'Usage' }]);
    if (!button) throw new Error('no button');
    hover(button);
    wrapper?.unmount();
    wrapper = null;
    expect(button.style.getPropertyValue('anchor-name')).toBe('');
  });
});
