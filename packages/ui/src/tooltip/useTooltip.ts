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

/**
 * The side of the trigger the tooltip opens on. It flips to the opposite side when there is no
 * room (Tooltip.vue's `position-try-fallbacks`).
 */
export type TooltipPlacement = 'top' | 'right' | 'bottom' | 'left';

/** Counts tooltips, so each one's anchor name is its own (many can be on screen at once). */
let anchors = 0;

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
 * the top layer.
 */
function setShown(element: HTMLElement, shown: boolean): void {
  if (shown) element.dataset['open'] = 'true';
  else delete element.dataset['open'];
  // With `force`, it does nothing when the popover is already in that state.
  if (typeof element.togglePopover === 'function') element.togglePopover(shown);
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
 * is a manual popover, so it sits in the top layer and no card or scroll container clips it.
 *
 * CSS anchor positioning places it (Tooltip.vue's styles): while it is open, the trigger is the
 * anchor named on the tooltip's `position-anchor`, so the engine keeps it beside the trigger as
 * either moves, flips it to the other side when there is no room, and keeps it in the window.
 */
export function useTooltip(
  trigger: Readonly<Ref<HTMLElement | null>>,
  tooltip: Readonly<Ref<HTMLElement | null>>,
  options: TooltipOptions,
): { readonly open: Readonly<Ref<boolean>>; readonly close: () => void } {
  const open = ref(false);
  let showTimer: ReturnType<typeof setTimeout> | undefined;
  let hideTimer: ReturnType<typeof setTimeout> | undefined;
  anchors += 1;
  const anchorName = `--nakama-tooltip-${String(anchors)}`;
  /** The trigger carrying the anchor name while the tooltip is open. */
  let anchored: HTMLElement | null = null;

  function clearTimers(): void {
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
    showTimer = undefined;
    hideTimer = undefined;
  }

  /**
   * Ties the tooltip to its trigger, on the side asked for. Through CSSOM, not a style attribute:
   * the app's CSP allows only stylesheets from 'self'. The trigger is named only while its tooltip
   * is open, so nothing the trigger's own styles say is overridden for longer than that.
   */
  function tie(element: HTMLElement, floating: HTMLElement): void {
    element.style.setProperty('anchor-name', anchorName);
    anchored = element;
    floating.style.setProperty('position-anchor', anchorName);
    floating.dataset['placement'] = options.placement?.() ?? 'top';
  }

  // Why it is open: the pointer is over the trigger or the tooltip, or focus is on the trigger.
  // It closes only when neither holds (WCAG 1.4.13): a pointer passing over a focused trigger
  // does not close its tooltip, nor does focus leaving one the pointer still rests on.
  let hovered = false;
  let focused = false;

  const handle: OpenTooltip = {
    close: () => {
      hide();
    },
    wantsOpen: () => focused,
    reopen: () => {
      show();
    },
  };

  function show(): void {
    clearTimers();
    const element = trigger.value;
    const floating = tooltip.value;
    if (!element || !floating || open.value) return;
    if (!options.enabled() || options.shouldOpen?.() === false) return;
    claim(handle);
    open.value = true;
    tie(element, floating);
    setShown(floating, true);
  }

  function hide(): void {
    clearTimers();
    if (!open.value) return;
    open.value = false;
    if (tooltip.value) setShown(tooltip.value, false);
    anchored?.style.removeProperty('anchor-name');
    anchored = null;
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
    if (hovered || focused) return;
    clearTimeout(showTimer);
    showTimer = undefined;
    if (!open.value || hideTimer !== undefined) return;
    hideTimer = setTimeout(() => {
      if (!hovered && !focused) hide();
    }, HIDE_GRACE_MS);
  }

  function pointerIn(): void {
    hovered = true;
    scheduleShow();
  }

  function pointerOut(): void {
    hovered = false;
    scheduleHide();
  }

  function focusIn(): void {
    focused = true;
    scheduleShow();
  }

  function focusOut(): void {
    focused = false;
    scheduleHide();
  }

  /** The pointer moved onto the open tooltip: it stays (hoverable content). */
  function tooltipIn(): void {
    hovered = true;
    clearTimeout(hideTimer);
    hideTimer = undefined;
  }

  const stopWatching = watch(
    [trigger, tooltip],
    ([element, floating], _previous, onCleanup) => {
      if (!element || !floating) return;
      floating.setAttribute('popover', 'manual');
      const focusable = options.focusTarget?.(element) ?? element;
      const unbind = [
        bind(element, { pointerenter: pointerIn, pointerleave: pointerOut }),
        bind(floating, { pointerenter: tooltipIn, pointerleave: pointerOut }),
        bind(focusable, { focusin: focusIn, focusout: focusOut }),
      ];
      onCleanup(() => {
        hovered = false;
        focused = false;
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
