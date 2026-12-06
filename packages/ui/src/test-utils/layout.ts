/**
 * Layout checks for stories' play functions (SHL-8): what happy-dom cannot test, because it lays
 * nothing out. They run in real WebKit under `pnpm test:stories`, and in Storybook's Interactions
 * panel. Plain DOM only (no Vitest), so the Storybook UI can run them too.
 */

/** The smallest hit area a control may have, in CSS pixels, both ways (Q31). */
export const MIN_HIT_PX = 44;

/** Rounding slack for comparing layout positions, in CSS pixels. */
const EPSILON_PX = 0.5;

/**
 * Slack for a story's waits on top of what the wait is for (a delay, a transition, a mocked
 * backend's answer): CI runners under load run timers and frames late. Story tests use it with
 * every `waitFor`, never `waitFor`'s 1 s default.
 */
export const LOAD_MARGIN_MS = 3000;

/**
 * How long a story waits for code to be highlighted: the first block loads Shiki and compiles its
 * grammar, which a loaded runner can take several seconds over.
 */
export const HIGHLIGHT_MARGIN_MS = 5 * LOAD_MARGIN_MS;

/**
 * How long `element`'s CSS transitions take, delays included, in milliseconds: the longest of its
 * `transition-duration` + `transition-delay` pairs, read from the computed style, so a wait follows
 * the tokens (`--duration-fast`, …) instead of a copy of them. 0 with reduced motion.
 */
export function transitionMs(element: Element): number {
  const style = getComputedStyle(element);
  const durations = cssSeconds(style.transitionDuration);
  const delays = cssSeconds(style.transitionDelay);
  const longest = Math.max(
    0,
    ...durations.map((duration, index) => duration + (delays[index % delays.length] ?? 0)),
  );
  return Math.ceil(longest * 1000);
}

/** A computed list of CSS times (`0.12s, 50ms`) in seconds. */
function cssSeconds(list: string): number[] {
  return list.split(',').map((part) => {
    const value = Number.parseFloat(part);
    return part.trim().endsWith('ms') ? value / 1000 : value;
  });
}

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

/** What counts as a control: what the user clicks or types in. */
const CONTROL = 'a[href], button, input, select, textarea, [role="button"], [role="link"]';

/**
 * How far a hit-area scan goes from a control's center, each way, in CSS pixels: past half of
 * MIN_HIT_PX with room to spare, so a hit area that reaches into a neighbour's still shows.
 */
const MAX_SCAN_PX = 96;

/** The most points sampled along each side of a control's drawn box, and the closest together. */
const MAX_SAMPLES = 24;
const MIN_SAMPLE_STEP_PX = 6;

/** The controls in `root` the user clicks: links, buttons and form fields that are shown. */
export function controls(root: ParentNode): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(CONTROL)].filter(
    (element) => element.getClientRects().length > 0,
  );
}

/** The control a point hits (the innermost), or null. */
function controlAt(document: Document, x: number, y: number): Element | null {
  return document.elementFromPoint(x, y)?.closest(CONTROL) ?? null;
}

/**
 * Whether `control` is within MIN_HIT_PX of an edge of the window, or of a scroll container around
 * it (a pane that scrolls apart), or outside one: its hit area may be cut off there.
 */
function nearAnEdge(control: HTMLElement, view: HTMLElement): boolean {
  const rect = control.getBoundingClientRect();
  const margin = MIN_HIT_PX;
  const edges = [new DOMRectReadOnly(0, 0, view.clientWidth, view.clientHeight)];
  for (let node = control.parentElement; node && node !== view; node = node.parentElement) {
    if (clips(node)) edges.push(node.getBoundingClientRect());
  }
  return edges.some(
    (edge) =>
      rect.top < edge.top + margin ||
      rect.left < edge.left + margin ||
      rect.bottom > edge.bottom - margin ||
      rect.right > edge.right - margin,
  );
}

/** Whether `node` cuts off what spills past it: any overflow but `visible`. */
function clips(node: Element): boolean {
  const { overflowX, overflowY } = getComputedStyle(node);
  return overflowX !== 'visible' || overflowY !== 'visible';
}

const SCROLLING = new Set(['auto', 'scroll']);

/** Whether the user scrolls `node`: a pane that scrolls apart (`hidden` and `clip` do not). */
function scrolls(node: Element): boolean {
  const { overflowX, overflowY } = getComputedStyle(node);
  return SCROLLING.has(overflowX) || SCROLLING.has(overflowY);
}

/** The closest pane the user scrolls around `element`, or null for the page itself. */
function paneOf(element: Element): Element | null {
  const view = element.ownerDocument.documentElement;
  for (let node = element.parentElement; node && node !== view; node = node.parentElement) {
    if (scrolls(node)) return node;
  }
  return null;
}

/** How far the page and every scroll container around `element` are scrolled, added up. */
function scrolled(element: Element): { x: number; y: number } {
  let x = 0;
  let y = 0;
  for (let node = element.parentElement; node; node = node.parentElement) {
    x += node.scrollLeft;
    y += node.scrollTop;
  }
  return { x, y };
}

/** A control's hit area: where the pointer hits it, measured through its center (up to MAX_SCAN_PX each way). */
export interface HitBox {
  readonly control: HTMLElement;
  /**
   * In content coordinates (scrolling added back), so boxes measured apart compare: within one
   * {@link pane} only, since panes scroll apart.
   */
  readonly box: DOMRectReadOnly;
  /** The closest scroll container around the control; null for the page. */
  readonly pane: Element | null;
  /** Other controls drawn over part of this one's own box, which take its clicks there. */
  readonly coveredBy: readonly Element[];
}

/**
 * Measures `control`'s hit area: from its center, how far the pointer can move left, right, up and
 * down and still hit it (padding and transparent `::before` extensions included, anything drawn
 * over it excluded), one pixel at a time, with `elementFromPoint`. Also samples its drawn box on a
 * grid for other controls that cover part of it. Scrolls it into the window first if it is near an
 * edge or outside.
 */
export function hitBox(control: HTMLElement): HitBox {
  const { ownerDocument: document } = control;
  const view = document.documentElement;
  if (nearAnEdge(control, view)) control.scrollIntoView({ block: 'center', inline: 'center' });
  const rect = control.getBoundingClientRect();
  const cx = rect.left + rect.width / 2;
  const cy = rect.top + rect.height / 2;
  const own = (x: number, y: number) => {
    const hit = controlAt(document, x, y);
    return hit !== null && control.contains(hit);
  };
  const reach = (dx: number, dy: number) => {
    let distance = 0;
    while (distance < MAX_SCAN_PX && own(cx + dx * (distance + 1), cy + dy * (distance + 1))) {
      distance += 1;
    }
    return distance;
  };
  const offset = scrolled(control);
  const box = own(cx, cy)
    ? new DOMRectReadOnly(
        cx - reach(-1, 0) + offset.x,
        cy - reach(0, -1) + offset.y,
        reach(-1, 0) + reach(1, 0) + 1,
        reach(0, -1) + reach(0, 1) + 1,
      )
    : new DOMRectReadOnly(cx + offset.x, cy + offset.y, 0, 0);

  const coveredBy = new Set<Element>();
  const left = Math.max(rect.left, 0);
  const right = Math.min(rect.right, window.innerWidth);
  const top = Math.max(rect.top, 0);
  const bottom = Math.min(rect.bottom, window.innerHeight);
  const stepX = Math.max(MIN_SAMPLE_STEP_PX, (right - left) / MAX_SAMPLES);
  const stepY = Math.max(MIN_SAMPLE_STEP_PX, (bottom - top) / MAX_SAMPLES);
  for (let y = top + 1; y < bottom - 1; y += stepY) {
    for (let x = left + 1; x < right - 1; x += stepX) {
      const hit = controlAt(document, x, y);
      if (hit && hit !== control && !control.contains(hit) && !hit.contains(control)) {
        coveredBy.add(hit);
      }
    }
  }
  return { control, box, pane: paneOf(control), coveredBy: [...coveredBy] };
}

/**
 * Q31's answer for a control drawn under MIN_HIT_PX tall: it keeps its drawn size, and its hit
 * area (see `hitBox`) still reaches MIN_HIT_PX. What is wrong with each of `buttons` that is not
 * drawn that way; an empty list when all are.
 */
export function extendedHitAreaProblems(buttons: readonly HTMLElement[]): string[] {
  return buttons.flatMap((control) => {
    const drawn = control.getBoundingClientRect().height;
    if (drawn >= MIN_HIT_PX) {
      return [
        `${describe(control)} is drawn ${Math.round(drawn)} px tall, not under ${MIN_HIT_PX}`,
      ];
    }
    const { height } = hitBox(control).box;
    return height < MIN_HIT_PX - EPSILON_PX
      ? [
          `${describe(control)} is drawn ${Math.round(drawn)} px tall, hit area ${Math.round(height)} px`,
        ]
      : [];
  });
}

/** Whether a hit area is under MIN_HIT_PX either way (Q31). */
function small({ box }: HitBox): boolean {
  return box.width < MIN_HIT_PX - EPSILON_PX || box.height < MIN_HIT_PX - EPSILON_PX;
}

function sizeOf({ box }: HitBox): string {
  return `${Math.round(box.width)} x ${Math.round(box.height)} px`;
}

/**
 * Q31's hit-area rules for every control in `root`: at least MIN_HIT_PX both ways, never
 * overlapping a neighbour's hit area, and never drawn over another control.
 *
 * Overlaps are compared within one scroll pane: two panes scroll apart, so their content
 * coordinates do not compare. Across a pane's edge, a neighbour's hit area that reaches in takes
 * the pointer there, which shrinks the control's own measured hit area, so the size rule still
 * catches it; a control drawn over another is caught wherever it is.
 *
 * `exempt` lists selectors of controls known to be too small, each waiting on its own fix. Every
 * one must still match a control and that control must still be too small, so an exemption fails
 * once it is no longer needed and has to be removed.
 */
export function hitAreaProblems(root: ParentNode, exempt: readonly string[] = []): string[] {
  const measured = controls(root).map(hitBox);
  const found: string[] = [];
  for (const selector of exempt) {
    const matching = measured.filter(({ control }) => control.matches(selector));
    if (matching.length === 0) found.push(`exempt "${selector}" matches no control: remove it`);
    for (const hit of matching.filter((one) => !small(one))) {
      found.push(
        `${describe(hit.control)} is exempt as "${selector}" but its hit area is ${sizeOf(hit)}: remove the exemption`,
      );
    }
  }
  for (const hit of measured) {
    if (small(hit) && !exempt.some((selector) => hit.control.matches(selector))) {
      found.push(`${describe(hit.control)} hit area ${sizeOf(hit)}`);
    }
    for (const other of hit.coveredBy) {
      found.push(`${describe(other)} is drawn over ${describe(hit.control)}`);
    }
  }
  measured.forEach((one, index) => {
    for (const other of measured.slice(index + 1)) {
      if (one.control.contains(other.control) || other.control.contains(one.control)) continue;
      if (one.pane !== other.pane) continue;
      if (intersects(one.box, other.box)) {
        found.push(`hit areas of ${describe(one.control)} and ${describe(other.control)} overlap`);
      }
    }
  });
  return found;
}

/** Waits until a story has settled enough to measure: fonts loaded and two frames painted. */
export async function settled(): Promise<void> {
  await document.fonts.ready;
  await nextFrame();
  await nextFrame();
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
