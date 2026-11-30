import { autoUpdate, computePosition, flip, offset, type Placement, shift } from '@floating-ui/dom';
import {
  type ComponentPublicInstance,
  getCurrentScope,
  onScopeDispose,
  type Ref,
  ref,
  watch,
} from 'vue';

import { claim, isWarm, type OpenTooltip, release } from './controller';

/** Hover or focus this long before a tooltip opens (unless one was just open). */
export const SHOW_DELAY_MS = 400;
/** A tooltip stays this long after the pointer leaves, so it can move onto the tooltip. */
export const HIDE_GRACE_MS = 150;
/** Space between the trigger and the tooltip, and kept free at the window's edges. */
const GAP_PX = 8;
const EDGE_PX = 8;

export type TooltipPlacement = Placement;

export interface TooltipOptions {
  /** Off: the tooltip never opens (an expanded sidebar names its links itself). */
  readonly enabled: () => boolean;
  /** Checked just before opening; false keeps it closed (text that is not cut off). */
  readonly shouldOpen?: () => boolean;
  readonly placement?: () => TooltipPlacement;
  /** Another element whose focus also opens it (a row link around a cut-off title). */
  readonly focusTarget?: (trigger: HTMLElement) => HTMLElement | null;
}

/**
 * Shows or hides the tooltip element: `data-open` (which its styles key on), and the popover in
 * the top layer where the engine has the Popover API (WebKit since Safari 17).
 */
function setShown(element: HTMLElement, shown: boolean): void {
  if (shown) element.dataset['open'] = 'true';
  else delete element.dataset['open'];
  if (typeof element.showPopover !== 'function') return;
  if (shown && !element.matches(':popover-open')) element.showPopover();
  if (!shown && element.matches(':popover-open')) element.hidePopover();
}

/** Adds `events` to `element`; returns what removes them. */
function bind(element: HTMLElement, events: Record<string, () => void>): () => void {
  for (const [name, listener] of Object.entries(events)) element.addEventListener(name, listener);
  return () => {
    for (const [name, listener] of Object.entries(events)) {
      element.removeEventListener(name, listener);
    }
  };
}

/**
 * A tooltip's behaviour: it opens on hover or focus of `trigger` after SHOW_DELAY_MS (at once
 * when another was just open), stays while the pointer is over the trigger or the tooltip, closes
 * on leave after HIDE_GRACE_MS, on blur, or on Esc, and is the only one open. The tooltip element
 * is a manual popover, so it sits in the top layer and no card or scroll container clips it;
 * Floating UI places it next to the trigger, flipping and shifting to stay in the window.
 */
export function useTooltip(
  trigger: Readonly<Ref<HTMLElement | null>>,
  tooltip: Readonly<Ref<HTMLElement | null>>,
  options: TooltipOptions,
): { readonly open: Readonly<Ref<boolean>>; readonly close: () => void } {
  const open = ref(false);
  let showTimer: ReturnType<typeof setTimeout> | undefined;
  let hideTimer: ReturnType<typeof setTimeout> | undefined;
  let stopUpdating: (() => void) | null = null;

  function clearTimers(): void {
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
    showTimer = undefined;
    hideTimer = undefined;
  }

  async function place(): Promise<void> {
    const anchor = trigger.value;
    const floating = tooltip.value;
    if (!anchor || !floating) return;
    const { x, y } = await computePosition(anchor, floating, {
      strategy: 'fixed',
      placement: options.placement?.() ?? 'top',
      middleware: [offset(GAP_PX), flip({ padding: EDGE_PX }), shift({ padding: EDGE_PX })],
    });
    // CSSOM, not a style attribute: the app's CSP allows only stylesheets from 'self'.
    floating.style.left = `${x}px`;
    floating.style.top = `${y}px`;
  }

  const handle: OpenTooltip = {
    close: () => {
      hide();
    },
  };

  function show(): void {
    clearTimers();
    const anchor = trigger.value;
    const floating = tooltip.value;
    if (!anchor || !floating || open.value) return;
    if (!options.enabled() || options.shouldOpen?.() === false) return;
    claim(handle);
    open.value = true;
    setShown(floating, true);
    stopUpdating = autoUpdate(anchor, floating, () => {
      void place();
    });
  }

  function hide(): void {
    clearTimers();
    if (!open.value) return;
    open.value = false;
    stopUpdating?.();
    stopUpdating = null;
    if (tooltip.value) setShown(tooltip.value, false);
    release(handle);
  }

  function scheduleShow(): void {
    clearTimeout(hideTimer);
    hideTimer = undefined;
    if (open.value || showTimer !== undefined) return;
    if (isWarm()) show();
    else showTimer = setTimeout(show, SHOW_DELAY_MS);
  }

  function scheduleHide(): void {
    clearTimeout(showTimer);
    showTimer = undefined;
    if (!open.value || hideTimer !== undefined) return;
    hideTimer = setTimeout(hide, HIDE_GRACE_MS);
  }

  function keepOpen(): void {
    clearTimeout(hideTimer);
    hideTimer = undefined;
  }

  const stopWatching = watch(
    [trigger, tooltip],
    ([anchor, floating], _previous, onCleanup) => {
      if (!anchor || !floating) return;
      floating.setAttribute('popover', 'manual');
      const unbind = [
        bind(anchor, { pointerenter: scheduleShow, pointerleave: scheduleHide }),
        bind(floating, { pointerenter: keepOpen, pointerleave: scheduleHide }),
      ];
      const focusable = options.focusTarget?.(anchor) ?? anchor;
      unbind.push(bind(focusable, { focusin: scheduleShow, focusout: scheduleHide }));
      onCleanup(() => {
        hide();
        for (const stop of unbind) stop();
      });
    },
    { immediate: true },
  );

  if (getCurrentScope()) {
    onScopeDispose(() => {
      stopWatching();
      hide();
    });
  }

  return { open, close: hide };
}

/** What `<Tooltip>`'s default slot gets: a ref for the trigger and the attributes linking it. */
export interface TooltipSlotProps {
  readonly trigger: (element: Element | ComponentPublicInstance | null) => void;
  readonly attrs: { 'aria-labelledby'?: string; 'aria-describedby'?: string };
}
