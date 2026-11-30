/** Whether `element` cuts its text off with an ellipsis: its content is wider than its box. */
export function isTruncated(element: HTMLElement): boolean {
  return element.scrollWidth > element.clientWidth;
}

/** The nearest link or button around `element`, whose focus can show its tooltip. */
export function closestFocusable(element: HTMLElement): HTMLElement | null {
  return element.closest<HTMLElement>('a[href], button');
}
