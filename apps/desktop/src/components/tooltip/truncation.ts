/** Whether `element` cuts its text off with an ellipsis: its content is wider than its box. */
export function isTruncated(element: HTMLElement): boolean {
  return element.scrollWidth > element.clientWidth;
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

/** Where `trigger`'s tooltip goes: its landmark, outside any link around it; else <body>. */
export function tooltipHost(trigger: HTMLElement): HTMLElement {
  return trigger.closest<HTMLElement>(LANDMARKS) ?? trigger.ownerDocument.body;
}
