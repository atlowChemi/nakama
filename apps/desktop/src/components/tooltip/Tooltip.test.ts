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

/** Buttons with tooltips, inside an element that counts the Esc presses reaching it. */
async function render(items: readonly Item[]): Promise<VueWrapper> {
  const Harness = defineComponent({
    setup() {
      return () =>
        h(
          'div',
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
  // The tooltips bind their listeners once their elements are in place.
  await nextTick();
  return wrapper;
}

function button(id: string): HTMLButtonElement {
  const element = document.querySelector(`[data-test="${id}"]`);
  if (!(element instanceof HTMLButtonElement)) throw new Error(`no button ${id}`);
  return element;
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
});
