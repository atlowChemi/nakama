import { vi } from 'vitest';

import { SHOW_DELAY_MS } from '../components/tooltip/useTooltip';

/**
 * Fakes the timers tooltips use (and the clock), leaving promises alone so flushPromises works.
 * Call after the component has mounted and loaded.
 */
export function fakeTooltipTimers(now = Date.now()): void {
  vi.useFakeTimers({
    now,
    toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'],
  });
}

/** The open tooltip, or null. Only one is ever open. */
export function openTooltip(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-test="tooltip"][data-open]');
}

/** The open tooltip's text, or null when none is open. */
export function openTooltipText(): string | null {
  return openTooltip()?.textContent ?? null;
}

/** Makes `element` cut its text off, or not, as layout would. */
export function setTruncated(element: Element, truncated: boolean): void {
  Object.defineProperty(element, 'clientWidth', { configurable: true, value: 100 });
  Object.defineProperty(element, 'scrollWidth', {
    configurable: true,
    value: truncated ? 300 : 100,
  });
}

/** Moves the pointer onto `element` and waits out the delay. Needs fakeTooltipTimers(). */
export function hover(element: Element): void {
  element.dispatchEvent(new Event('pointerenter'));
  vi.advanceTimersByTime(SHOW_DELAY_MS);
}

/** Moves the pointer off `element` and waits out the grace period. */
export function unhover(element: Element): void {
  element.dispatchEvent(new Event('pointerleave'));
  vi.advanceTimersByTime(1_000);
}
