/**
 * The app's one open tooltip. Opening one closes the other, Esc closes it from anywhere, and for a
 * moment after one closes the next opens at once, so moving along a row of icons reads as one
 * tooltip following the pointer (WCAG 1.4.13: dismissible, hoverable, persistent).
 */

export interface OpenTooltip {
  readonly close: () => void;
  /** Whether it should still show (its trigger has focus), after another took its place. */
  readonly wantsOpen: () => boolean;
  /** Shows it again, at once. */
  readonly reopen: () => void;
}

/** How long after a tooltip closes the next one still opens without the delay. */
export const WARM_MS = 500;

let current: OpenTooltip | null = null;
/** The tooltip the open one replaced: back when that one closes, if its trigger still has focus. */
let displaced: OpenTooltip | null = null;
let closedAt = Number.NEGATIVE_INFINITY;
let listening = false;

function onKeydown(event: KeyboardEvent): void {
  // An IME uses Esc to cancel a composition; that Esc is not for the tooltip.
  if (event.key !== 'Escape' || event.isComposing || !current) return;
  // Esc dismisses the tooltip only: a dialog or review behind it stays open.
  event.stopPropagation();
  event.preventDefault();
  // Dismissed: nothing comes back in its place.
  displaced = null;
  current.close();
}

/** Whether a tooltip opens without the delay: one is open, or one closed a moment ago. */
export function isWarm(): boolean {
  return current !== null || Date.now() - closedAt < WARM_MS;
}

/** Makes `tooltip` the open one, closing any other. */
export function claim(tooltip: OpenTooltip): void {
  if (current && current !== tooltip) {
    const replaced = current;
    replaced.close();
    displaced = replaced;
  }
  if (displaced === tooltip) displaced = null;
  current = tooltip;
  if (!listening) {
    listening = true;
    // Capture, so Esc reaches the tooltip before handlers on the focused element.
    document.addEventListener('keydown', onKeydown, true);
  }
}

/** Records that `tooltip` closed. */
export function release(tooltip: OpenTooltip): void {
  if (displaced === tooltip) displaced = null;
  if (current !== tooltip) return;
  current = null;
  closedAt = Date.now();
  // A focused item's tooltip, pushed aside by hovering another, comes back (WCAG 1.4.13).
  const back = displaced;
  displaced = null;
  if (back?.wantsOpen()) back.reopen();
}

/** The open tooltip, for tests. */
export function openTooltip(): OpenTooltip | null {
  return current;
}

/** Forgets the open tooltip and the warm period, for tests. */
export function resetTooltips(): void {
  displaced = null;
  current?.close();
  current = null;
  closedAt = Number.NEGATIVE_INFINITY;
}
