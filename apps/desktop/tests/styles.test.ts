import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

// Paths, not `new URL(…, import.meta.url)`: Vite turns that into an import of the component.
const SRC = join(dirname(fileURLToPath(import.meta.url)), '..', 'src');
const SOURCES = {
  sidebar: readFileSync(join(SRC, 'shell', 'AppSidebar.vue'), 'utf8'),
  tooltip: readFileSync(join(SRC, 'components', 'tooltip', 'Tooltip.vue'), 'utf8'),
  appearance: readFileSync(join(SRC, 'screens', 'settings', 'AppearanceSetting.vue'), 'utf8'),
  base: readFileSync(join(SRC, 'styles', 'base.css'), 'utf8'),
};

/** The declarations of the first rule for exactly `selector` in `css`, without whitespace. */
function rule(css: string, selector: string): string {
  const escaped = selector.replaceAll(/[.*+?^${}()|[\]\\]/g, String.raw`\$&`);
  const match = new RegExp(String.raw`(?:^|\n)${escaped}\s*\{([^}]*)\}`).exec(css);
  return (match?.[1] ?? '').replaceAll(/\s+/g, '');
}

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

// Happy-dom has no layout and does not apply component styles, so these rules are checked as
// written; the measurements in real WebKit are recorded in the PR.
describe('rules only a browser applies', () => {
  it('takes the rail footer link out of the Tab order', () => {
    expect(rule(styleOf(SOURCES.sidebar), '.sidebar--rail .fade--hide')).toContain(
      'visibility:hidden',
    );
  });

  it('never clips a sidebar row, so the badge stays whole; only the label is clipped', () => {
    const css = styleOf(SOURCES.sidebar);
    expect(rule(css, '.nav-link')).not.toContain('overflow:hidden');
    expect(rule(css, '.nav-label')).toContain('overflow:hidden');
  });

  it('draws the badge from its capped data-count', () => {
    expect(rule(styleOf(SOURCES.sidebar), '.badge::after')).toContain('content:attr(data-count)');
  });

  it('gives the 36 px appearance segments a 44 px hit area (Q31)', () => {
    const input = rule(styleOf(SOURCES.appearance), '.segment-input');
    // A native radio ignores insets; only an explicit size stretches it.
    expect(input).toContain('appearance:none');
    expect(input).toContain('top:-7px');
    expect(input).toContain('height:calc(100%+14px)');
    expect(input).toContain('width:100%');
  });

  it('gives every 36 px button a 44 px hit area (Q31)', () => {
    expect(rule(SOURCES.base, '.btn::before')).toContain('inset:-5px0');
    expect(rule(SOURCES.base, '.btn')).toContain('min-height:36px');
  });
});
