import type { computePosition as ComputePosition } from '@floating-ui/dom';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h, nextTick } from 'vue';

import { fakeTooltipTimers, openTooltipText } from '../../test-utils/tooltip';
import { resetTooltips } from './controller';
import Tooltip from './Tooltip.vue';
import { HIDE_GRACE_MS, SHOW_DELAY_MS, type TooltipSlotProps } from './useTooltip';

const floating = vi.hoisted(() => ({
  computePosition: vi.fn<typeof ComputePosition>(async () =>
    Promise.resolve({
      x: 12,
      y: 34,
      placement: 'right' as const,
      strategy: 'fixed' as const,
      middlewareData: {},
    }),
  ),
  stopUpdating: vi.fn<() => void>(),
}));

// Floating UI's own middleware stays real; placing and tracking are recorded.
vi.mock(import('@floating-ui/dom'), async (importOriginal) => {
  const actual = await importOriginal();
  return {
    ...actual,
    computePosition: floating.computePosition,
    autoUpdate: (_reference, _floating, update) => {
      update();
      return () => {
        floating.stopUpdating();
      };
    },
  };
});

let wrapper: VueWrapper | null = null;

async function render(): Promise<HTMLButtonElement> {
  const Harness = defineComponent({
    setup: () => () =>
      h('main', [
        h(
          Tooltip,
          { text: 'Usage', mode: 'label', placement: 'right' },
          {
            default: (tip: TooltipSlotProps) =>
              h('button', { ref: tip.trigger, ...tip.attrs, type: 'button' }),
          },
        ),
      ]),
  });
  wrapper = mount(Harness, { attachTo: document.body });
  await nextTick();
  await nextTick();
  const button = document.querySelector('button');
  if (!button) throw new Error('no button');
  return button;
}

describe('tooltip placement', () => {
  beforeEach(() => {
    floating.computePosition.mockClear();
    floating.stopUpdating.mockClear();
    fakeTooltipTimers();
  });

  afterEach(() => {
    resetTooltips();
    wrapper?.unmount();
    wrapper = null;
    vi.useRealTimers();
  });

  it('places the tooltip with offset, flip and shift, in fixed coordinates', async () => {
    const button = await render();
    button.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(openTooltipText()).toBe('Usage');
    await flushPromises();

    const tip = document.querySelector<HTMLElement>('[data-test="tooltip"]');
    expect(floating.computePosition).toHaveBeenCalledTimes(1);
    const [reference, element, options] = floating.computePosition.mock.calls[0] ?? [];
    expect(reference).toBe(button);
    expect(element).toBe(tip);
    expect(options?.strategy).toBe('fixed');
    expect(options?.placement).toBe('right');
    expect(options?.middleware?.map((middleware) => (middleware ? middleware.name : null))).toEqual(
      ['offset', 'flip', 'shift'],
    );
    expect(tip?.style.left).toBe('12px');
    expect(tip?.style.top).toBe('34px');
  });

  it('stops tracking the trigger when it closes', async () => {
    const button = await render();
    button.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(SHOW_DELAY_MS);
    expect(floating.stopUpdating).not.toHaveBeenCalled();

    button.dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(HIDE_GRACE_MS);
    expect(openTooltipText()).toBeNull();
    expect(floating.stopUpdating).toHaveBeenCalledTimes(1);
  });
});
