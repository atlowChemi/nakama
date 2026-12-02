import axe from 'axe-core';

export type Theme = 'light' | 'dark';

/**
 * A timeout for a test that runs axe: two full runs (both themes) under happy-dom take seconds on a
 * busy CI runner, past Vitest's 5 s default. Components and screens with stories get axe in real
 * WebKit from `pnpm test:stories` instead; this is for the states no story shows.
 */
export const AXE_TIMEOUT_MS = 30_000;

/**
 * A mounted wrapper's root element. Vue Test Utils types `wrapper.element` as `any` (it is the
 * component's `$el`), so this checks that it is an element before tests use it as one.
 */
export function rootElement(wrapper: { readonly element: unknown }): Element {
  const { element } = wrapper;
  if (!(element instanceof Element)) throw new TypeError('the component has no root element');
  return element;
}

/**
 * Runs axe over a mounted element in both themes (PRD 06 AC-7) and returns the violations, each
 * tagged with the theme it was found in. Mount with `attachTo: document.body` first. Pass
 * `document.body` to check a whole page, landmarks included.
 *
 * Under happy-dom nothing is laid out, so axe reports color contrast as incomplete rather than as a
 * violation; tests/tokens.test.ts checks every token pair for contrast instead.
 */
export async function axeViolations(element: Element): Promise<string[]> {
  // A whole page (the app mounted on <body>) must keep all content in landmarks (`region`); a
  // component checked on its own has no page around it, so that rule cannot apply to it.
  const page = element === document.body;
  const root = document.documentElement;
  const before = root.dataset.theme;
  const found: string[] = [];
  try {
    for (const theme of ['light', 'dark'] as const satisfies readonly Theme[]) {
      root.dataset.theme = theme;
      // oxlint-disable-next-line no-await-in-loop -- axe refuses to run twice at once
      const results = await axe.run(element, {
        rules: {
          region: { enabled: page },
          'page-has-heading-one': { enabled: false },
          // Experimental in axe, so off by default: a name that does not start with the visible
          // label breaks voice control (WCAG 2.5.3).
          'label-content-name-mismatch': { enabled: true },
        },
      });
      for (const violation of results.violations) {
        const targets = violation.nodes.map((node) => node.target.join(' ')).join(', ');
        found.push(`[${theme}] ${violation.id}: ${violation.help} (${targets})`);
      }
    }
  } finally {
    if (before === undefined) delete root.dataset.theme;
    else root.dataset.theme = before;
  }
  return found;
}
