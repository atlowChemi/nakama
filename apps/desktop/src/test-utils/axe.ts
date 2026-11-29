import axe from 'axe-core';

export type Theme = 'light' | 'dark';

/**
 * Runs axe over a mounted element in both themes (PRD 06 AC-7) and returns the violations, each
 * tagged with the theme it was found in. Mount with `attachTo: document.body` first.
 *
 * Under happy-dom nothing is laid out, so axe reports color contrast as incomplete rather than as a
 * violation; tests/tokens.test.ts checks every token pair for contrast instead.
 */
export async function axeViolations(element: Element): Promise<string[]> {
  const root = document.documentElement;
  const before = root.dataset.theme;
  const found: string[] = [];
  try {
    for (const theme of ['light', 'dark'] as const satisfies readonly Theme[]) {
      root.dataset.theme = theme;
      // Components are not pages, so page-level rules (landmarks, a main heading) do not apply.
      // oxlint-disable-next-line no-await-in-loop -- axe refuses to run twice at once
      const results = await axe.run(element, {
        rules: { region: { enabled: false }, 'page-has-heading-one': { enabled: false } },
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
