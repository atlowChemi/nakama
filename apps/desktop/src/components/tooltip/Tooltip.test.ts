import { mount, type VueWrapper } from '@vue/test-utils';
import { computeAccessibleDescription, computeAccessibleName } from 'dom-accessibility-api';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h, nextTick } from 'vue';

import { axeViolations } from '../../test-utils/axe';
import { fakeTooltipTimers, openTooltipText, setTruncated } from '../../test-utils/tooltip';
import { resetTooltips, WARM_MS } from './controller';
import Tooltip from './Tooltip.vue';
import { HIDE_GRACE_MS, SHOW_DELAY_MS, type TooltipSlotProps } from './useTooltip';

interface Item {
  readonly id: string;
  readonly text: string;
  readonly mode: 'label' | 'description' | 'redundant';
  /** What the button shows; an icon-only button shows nothing readable. */
  readonly content: string;
  readonly onlyWhenTruncated?: boolean;
}

let wrapper: VueWrapper | null = null;
let escapesSeen = 0;

/** Buttons with tooltips, in a landmark that counts the Esc presses reaching it. */
async function render(items: readonly Item[]): Promise<VueWrapper> {
  const Harness = defineComponent({
    setup() {
      return () =>
        h(
          'main',
          {
            onKeydown: (event: KeyboardEvent) => {
              if (event.key === 'Escape') escapesSeen += 1;
            },
          },
          items.map((item) =>
            h(
              Tooltip,
              { text: item.text, mode: item.mode, onlyWhenTruncated: item.onlyWhenTruncated },
              {
                default: (tip: TooltipSlotProps) =>
                  h(
                    'button',
                    { ref: tip.trigger, ...tip.attrs, type: 'button', 'data-test': item.id },
                    item.content === '' ? [h('svg', { 'aria-hidden': 'true' })] : item.content,
                  ),
              },
            ),
          ),
        );
    },
  });
  wrapper = mount(Harness, { attachTo: document.body });
  // The tooltips find their landmark, then bind their listeners once their elements are in place.
  await nextTick();
  await nextTick();
  return wrapper;
}

function button(id: string): HTMLButtonElement {
  const element = document.querySelector(`[data-test="${id}"]`);
  if (!(element instanceof HTMLButtonElement)) throw new Error(`no button ${id}`);
  return element;
}

/** Hovers a button until its tooltip opens. */
function hoverOpen(id: string): void {
  button(id).dispatchEvent(new Event('pointerenter'));
  vi.advanceTimersByTime(SHOW_DELAY_MS);
}

function tooltipElement(): HTMLElement {
  const element = document.querySelector<HTMLElement>('[data-test="tooltip"][data-open]');
  if (!element) throw new Error('no tooltip is open');
  return element;
}

const ICON: Item = { id: 'icon', text: 'Usage', mode: 'label', content: '' };
const SAVE: Item = { id: 'save', text: 'Saves a copy first', mode: 'description', content: 'Save' };
const TITLE: Item = {
  id: 'title',
  text: 'A long session title',
  mode: 'redundant',
  content: 'A long session title',
  onlyWhenTruncated: true,
};

describe('Tooltip', () => {
  beforeEach(() => {
    escapesSeen = 0;
    fakeTooltipTimers();
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    vi.useRealTimers();
  });

  it('opens on hover after a short delay', async () => {
    await render([ICON]);
    button('icon').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS - 1);
    expect(openTooltipText()).toBeNull();
    vi.advanceTimersByTime(1);
    expect(openTooltipText()).toBe('Usage');
  });

  it('opens on keyboard focus after the same delay, and closes on blur', async () => {
    await render([ICON]);
    button('icon').focus();
    expect(openTooltipText()).toBeNull();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');

    button('icon').blur();
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBeNull();
  });

  it('never opens when the pointer only passes over', async () => {
    await render([ICON]);
    button('icon').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS / 2);
    button('icon').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBeNull();
  });

  it('opens at once when moving from one tooltip to the next, and only one is open', async () => {
    await render([ICON, SAVE]);
    button('icon').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');

    button('icon').dispatchEvent(new Event('pointerleave'));
    button('save').dispatchEvent(new Event('pointerenter'));
    expect(openTooltipText()).toBe('Saves a copy first');
    expect(document.querySelectorAll('[data-test="tooltip"][data-open]')).toHaveLength(1);

    // A while after the last one closed, the delay is back.
    button('save').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS + WARM_MS);
    button('icon').dispatchEvent(new Event('pointerenter'));
    expect(openTooltipText()).toBeNull();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');
  });

  it('stays open while the pointer moves onto it, and closes after it leaves', async () => {
    await render([ICON]);
    button('icon').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);

    button('icon').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS / 2);
    const tip = tooltipElement();
    tip.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(HIDE_GRACE_MS * 4);
    expect(openTooltipText()).toBe('Usage');

    tip.dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBeNull();
  });

  it('closes on Esc, which goes no further', async () => {
    await render([ICON]);
    button('icon').focus();
    vi.advanceTimersByTime(SHOW_DELAY_MS);

    button('icon').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(openTooltipText()).toBeNull();
    expect(escapesSeen).toBe(0);

    // With no tooltip open, Esc reaches the page as usual.
    button('icon').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(escapesSeen).toBe(1);
  });

  it('shows text that fits only when it is cut off', async () => {
    await render([TITLE]);
    setTruncated(button('title'), false);
    button('title').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBeNull();

    button('title').dispatchEvent(new Event('pointerleave'));
    setTruncated(button('title'), true);
    button('title').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('A long session title');
  });

  it('names an icon-only button, describes a labelled one, and repeats nothing', async () => {
    await render([ICON, SAVE, TITLE]);

    expect(computeAccessibleName(button('icon'))).toBe('Usage');
    expect(computeAccessibleDescription(button('icon'))).toBe('');

    expect(computeAccessibleName(button('save'))).toBe('Save');
    expect(computeAccessibleDescription(button('save'))).toBe('Saves a copy first');

    // The full text is the button's own; the tooltip only shows it again, so it is hidden.
    setTruncated(button('title'), true);
    button('title').focus();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(computeAccessibleName(button('title'))).toBe('A long session title');
    expect(computeAccessibleDescription(button('title'))).toBe('');
    expect(tooltipElement().getAttribute('aria-hidden')).toBe('true');
  });

  it('has no axe violations while open, in either theme', async () => {
    await render([ICON, SAVE]);
    button('save').focus();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Saves a copy first');
    vi.useRealTimers();

    expect(await axeViolations(document.body)).toEqual([]);
  });
  it('stays open on a focused trigger while the pointer passes over it', async () => {
    await render([ICON]);
    button('icon').focus();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');

    button('icon').dispatchEvent(new Event('pointerenter'));
    button('icon').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS * 4);
    expect(openTooltipText()).toBe('Usage');
    tooltipElement().dispatchEvent(new Event('pointerenter'));
    tooltipElement().dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS * 4);
    expect(openTooltipText()).toBe('Usage');

    // Neither focus nor pointer: it closes.
    button('icon').blur();
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBeNull();
  });

  it('comes back on the focused item after the pointer visits another', async () => {
    await render([ICON, SAVE]);
    button('icon').focus();
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');

    button('save').dispatchEvent(new Event('pointerenter'));
    expect(openTooltipText()).toBe('Saves a copy first');
    button('save').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBe('Usage');

    // Not after Esc, which dismisses: nothing returns in place of what it closed.
    button('save').dispatchEvent(new Event('pointerenter'));
    button('save').dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
    );
    expect(openTooltipText()).toBeNull();
  });

  it('stays open under the pointer when focus moves away', async () => {
    await render([ICON]);
    button('icon').focus();
    button('icon').dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    button('icon').blur();
    vi.advanceTimersByTime(HIDE_GRACE_MS * 4);
    expect(openTooltipText()).toBe('Usage');
  });

  it('opens at once for a moment after one closed, then waits again', async () => {
    await render([ICON, SAVE]);
    hoverOpen('icon');
    button('icon').dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBeNull();

    // Within the warm window: no delay.
    vi.advanceTimersByTime(WARM_MS - HIDE_GRACE_MS - 1);
    button('save').dispatchEvent(new Event('pointerenter'));
    expect(openTooltipText()).toBe('Saves a copy first');
  });

  it('takes Esc for itself, but not while an input method is composing', async () => {
    await render([ICON]);
    hoverOpen('icon');

    const composing = new KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      cancelable: true,
      isComposing: true,
    });
    button('icon').dispatchEvent(composing);
    expect(openTooltipText()).toBe('Usage');
    expect(composing.defaultPrevented).toBe(false);

    const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    button('icon').dispatchEvent(escape);
    expect(openTooltipText()).toBeNull();
    expect(escape.defaultPrevented).toBe(true);
  });

  it('is a manual popover, shown and hidden in the top layer', async () => {
    const toggle = vi.fn<(force?: boolean) => boolean>(() => true);
    vi.stubGlobal('HTMLElement', HTMLElement);
    Object.defineProperty(HTMLElement.prototype, 'togglePopover', {
      configurable: true,
      value: toggle,
    });
    try {
      await render([ICON]);
      hoverOpen('icon');
      expect(tooltipElement().getAttribute('popover')).toBe('manual');
      expect(toggle).toHaveBeenLastCalledWith(true);
      button('icon').dispatchEvent(new Event('pointerleave'));
      vi.advanceTimersByTime(HIDE_GRACE_MS);
      expect(toggle).toHaveBeenLastCalledWith(false);
    } finally {
      Reflect.deleteProperty(HTMLElement.prototype, 'togglePopover');
      vi.unstubAllGlobals();
    }
  });

  it('lives in the landmark of its trigger, outside the trigger', async () => {
    await render([ICON]);
    const tip = document.querySelector('[data-test="tooltip"]');
    // In a layer of its own at the end of the landmark, never among the landmark's own children.
    const layer = tip?.parentElement;
    expect(layer?.hasAttribute('data-tooltip-layer')).toBe(true);
    expect(layer?.parentElement?.tagName).toBe('MAIN');
    expect(layer?.parentElement?.lastElementChild).toBe(layer);
    expect(button('icon').contains(tip)).toBe(false);
  });

  it('stops listening when it unmounts', async () => {
    await render([ICON]);
    const trigger = button('icon');
    const removed = vi.spyOn(trigger, 'removeEventListener');
    wrapper?.unmount();
    wrapper = null;
    expect(removed.mock.calls.map(([name]) => name).toSorted()).toEqual([
      'focusin',
      'focusout',
      'pointerenter',
      'pointerleave',
    ]);
    trigger.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBeNull();
  });
});
