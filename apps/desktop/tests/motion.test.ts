import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

// Paths, not `new URL(…, import.meta.url)`: Vite turns that into an import of the component.
const SRC = join(dirname(fileURLToPath(import.meta.url)), '..', 'src');
const SOURCES = {
  sidebar: readFileSync(join(SRC, 'shell', 'AppSidebar.vue'), 'utf8'),
  tooltip: readFileSync(join(SRC, 'components', 'tooltip', 'Tooltip.vue'), 'utf8'),
};

/** A component's `<style>` block. */
function styleOf(source: string): string {
  return /<style[^>]*>([\s\S]*?)<\/style>/.exec(source)?.[1] ?? '';
}

const MOTION_OK = '@media (prefers-reduced-motion: no-preference)';

/** Splits `css` into what sits inside MOTION_OK blocks and what sits outside them. */
function splitByMotionQuery(css: string): { inside: string; outside: string } {
  let inside = '';
  let outside = '';
  let rest = css;
  for (;;) {
    const start = rest.indexOf(MOTION_OK);
    if (start === -1) break;
    outside += rest.slice(0, start);
    let depth = 0;
    let end = rest.indexOf('{', start);
    for (; end < rest.length; end += 1) {
      if (rest[end] === '{') depth += 1;
      if (rest[end] === '}') depth -= 1;
      if (depth === 0) break;
    }
    inside += rest.slice(start, end + 1);
    rest = rest.slice(end + 1);
  }
  return { inside, outside: outside + rest };
}

describe('motion', () => {
  it.each([
    { name: 'the sidebar', source: SOURCES.sidebar, property: 'width' },
    { name: 'tooltips', source: SOURCES.tooltip, property: 'opacity' },
  ])('animates $name only when reduced motion is off', ({ source, property }) => {
    const { inside, outside } = splitByMotionQuery(styleOf(source));
    // With reduced motion, nothing transitions: the change is instant.
    expect(outside).not.toMatch(/\b(transition|animation)\s*:/);
    expect(inside).toMatch(new RegExp(`transition:[^;]*\\b${property}\\b`));
    // The timing comes from the design tokens.
    expect(inside).toContain('var(--ease-standard)');
  });
});
