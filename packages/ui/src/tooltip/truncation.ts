/**
 * Whether `element` cuts its text off: its content is wider than its box (an ellipsis on one line)
 * or taller (lines clamped with `line-clamp`).
 */
export function isTruncated(element: HTMLElement): boolean {
  return element.scrollWidth > element.clientWidth || element.scrollHeight > element.clientHeight;
}

/** The nearest link or button around `element`, whose focus can show its tooltip. */
export function closestFocusable(element: HTMLElement): HTMLElement | null {
  return element.closest<HTMLElement>('a[href], button');
}

/** Landmarks a tooltip can live in, so all page content stays inside one (axe `region`). */
const LANDMARKS = [
  'main',
  'nav',
  'aside',
  'dialog',
  '[role="main"]',
  '[role="navigation"]',
  '[role="complementary"]',
  '[role="region"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
].join(', ');

/** Marks an element whose only content is tooltips: see `tooltipHost`. */
export const TOOLTIP_LAYER = 'data-tooltip-layer';

/** A new, empty layer at the end of `parent`. */
function addLayer(parent: HTMLElement): HTMLElement {
  const layer = parent.ownerDocument.createElement('div');
  layer.setAttribute(TOOLTIP_LAYER, '');
  parent.append(layer);
  return layer;
}

/**
 * Where `trigger`'s tooltip goes: the tooltip layer of its landmark, so the page keeps all content
 * in landmarks while the tooltip stays outside the trigger and any link around it.
 *
 * Never the landmark itself: Vue patches a landmark's children (a <main> holds the routed screen)
 * and uses their next siblings as anchors, so a teleported tooltip there becomes the anchor for
 * the next screen and, once removed with the old one, breaks the patch (the main area went blank
 * on leaving Home). A layer is an element of its own that stays put and that Vue never patches
 * inside. The shell renders one in each landmark (AppShell, AppSidebar); elsewhere (a dialog, a
 * component on its own) one is added at the end of the landmark, or of <body>, on first use.
 */
export function tooltipHost(trigger: HTMLElement): HTMLElement {
  const landmark = trigger.closest<HTMLElement>(LANDMARKS) ?? trigger.ownerDocument.body;
  const layer = [...landmark.children].find(
    (child): child is HTMLElement =>
      child instanceof HTMLElement && child.hasAttribute(TOOLTIP_LAYER),
  );
  return layer ?? addLayer(landmark);
}
