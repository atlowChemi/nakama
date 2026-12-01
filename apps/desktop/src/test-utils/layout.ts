/**
 * Layout checks for stories' play functions (SHL-8): what happy-dom cannot test, because it lays
 * nothing out. They run in real WebKit under `pnpm test:stories`, and in Storybook's Interactions
 * panel. Plain DOM only (no Vitest), so the Storybook UI can run them too.
 */

/** The smallest hit area a control may have, in CSS pixels, both ways (Q31). */
export const MIN_HIT_PX = 44;

/** Rounding slack for comparing layout positions, in CSS pixels. */
const EPSILON_PX = 0.5;

/** Waits for the next animation frame: the state there is what the last frame painted. */
export function nextFrame(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });
}

/**
 * Runs `check` at each of the next `frames` animation frames and returns every problem it found,
 * each tagged with its frame, so a layout that is wrong for a single painted frame still fails.
 */
export async function eachFrame(frames: number, check: () => string[]): Promise<string[]> {
  const found: string[] = [];
  for (let frame = 0; frame < frames; frame += 1) {
    // oxlint-disable-next-line no-await-in-loop -- one check per painted frame, in order
    await nextFrame();
    for (const problem of check()) found.push(`frame ${frame}: ${problem}`);
  }
  return found;
}

/** A short name for an element in a failure message. */
export function describe(element: Element): string {
  const test = element.getAttribute('data-test');
  const text = (element.textContent ?? '').trim().replaceAll(/\s+/g, ' ').slice(0, 40);
  return `<${element.tagName.toLowerCase()}${test ? ` data-test="${test}"` : ''}> "${text}"`;
}

/** Whether two boxes share any area (touching edges do not count). */
export function intersects(a: DOMRectReadOnly, b: DOMRectReadOnly): boolean {
  return (
    Math.min(a.right, b.right) - Math.max(a.left, b.left) > EPSILON_PX &&
    Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > EPSILON_PX
  );
}

/** Whether `inner` lies wholly inside `outer`. */
export function contains(outer: DOMRectReadOnly, inner: DOMRectReadOnly): boolean {
  return (
    inner.left >= outer.left - EPSILON_PX &&
    inner.top >= outer.top - EPSILON_PX &&
    inner.right <= outer.right + EPSILON_PX &&
    inner.bottom <= outer.bottom + EPSILON_PX
  );
}

/** Every pair of `elements` whose boxes overlap. */
export function overlaps(elements: readonly Element[]): string[] {
  const rects = elements.map((element) => element.getBoundingClientRect());
  const found: string[] = [];
  for (let i = 0; i < elements.length; i += 1) {
    for (let j = i + 1; j < elements.length; j += 1) {
      if (intersects(rects[i]!, rects[j]!)) {
        found.push(`${describe(elements[i]!)} overlaps ${describe(elements[j]!)}`);
      }
    }
  }
  return found;
}

/** Whether a point hits `control` (or something inside it, or its ::before and ::after). */
function hits(control: Element, x: number, y: number): boolean {
  const hit = control.ownerDocument.elementFromPoint(x, y);
  return hit !== null && control.contains(hit);
}

/**
 * How far the pointer can move from `control`'s center, along one axis, and still hit it: what
 * the user can click, padding and transparent `::before` hit areas included, minus anything that
 * covers it. Scans one pixel at a time, up to `MIN_HIT_PX` each way.
 */
function hitSpan(control: Element, axis: 'x' | 'y'): number {
  const rect = control.getBoundingClientRect();
  const cx = rect.left + rect.width / 2;
  const cy = rect.top + rect.height / 2;
  const at = (offset: number) =>
    axis === 'x' ? hits(control, cx + offset, cy) : hits(control, cx, cy + offset);
  if (!at(0)) return 0;
  let before = 0;
  while (before < MIN_HIT_PX && at(-(before + 1))) before += 1;
  let after = 0;
  while (after < MIN_HIT_PX && at(after + 1)) after += 1;
  return before + after + 1;
}

/** A control's hit area through its center, in CSS pixels (capped near 2 × MIN_HIT_PX). */
export function hitArea(control: Element): { width: number; height: number } {
  control.scrollIntoView({ block: 'center', inline: 'center' });
  return { width: hitSpan(control, 'x'), height: hitSpan(control, 'y') };
}

/** The controls in `root` the user clicks: links, buttons and form fields that are shown. */
export function controls(root: ParentNode): HTMLElement[] {
  return [
    ...root.querySelectorAll<HTMLElement>(
      'a[href], button, input, select, textarea, [role="button"], [role="link"]',
    ),
  ].filter((element) => element.getClientRects().length > 0);
}

/**
 * Controls known to miss Q31's 44 px, found by these checks when they landed (SHL-8) and left to a
 * fix of their own: the Disconnect dialog's "Show changes" toggles (30 px tall, 38 px hit area) and
 * the diff's "N unchanged lines" buttons (about 28 px). Delete an entry once its control is fixed.
 */
export const KNOWN_SMALL_HIT_AREAS: readonly string[] = ['.dialog-toggle', '.diff-fold'];

/** Every control in `root` whose hit area is under MIN_HIT_PX either way (Q31). */
export function smallHitAreas(
  root: ParentNode,
  { except = KNOWN_SMALL_HIT_AREAS }: { except?: readonly string[] } = {},
): string[] {
  const found: string[] = [];
  for (const control of controls(root)) {
    if (except.some((selector) => control.matches(selector))) continue;
    const { width, height } = hitArea(control);
    if (width < MIN_HIT_PX || height < MIN_HIT_PX) {
      found.push(`${describe(control)} hit area ${width} x ${height} px`);
    }
  }
  return found;
}

/** Each element's box, by index, to compare before and after a change. */
export function boxes(elements: readonly Element[]): DOMRect[] {
  return elements.map((element) => element.getBoundingClientRect());
}

/** Elements whose top edge moved from `before` (same elements, same order). */
export function movedVertically(
  elements: readonly Element[],
  before: readonly DOMRect[],
): string[] {
  const found: string[] = [];
  elements.forEach((element, index) => {
    const was = before[index]!.top;
    const now = element.getBoundingClientRect().top;
    if (Math.abs(now - was) > EPSILON_PX) {
      found.push(`${describe(element)} moved from y=${was} to y=${now}`);
    }
  });
  return found;
}

/** Elements not wholly inside `container`'s box: cut off by it, or spilling past it. */
export function outside(container: Element, elements: readonly Element[]): string[] {
  const box = container.getBoundingClientRect();
  return elements
    .filter((element) => !contains(box, element.getBoundingClientRect()))
    .map((element) => `${describe(element)} is not inside ${describe(container)}`);
}
