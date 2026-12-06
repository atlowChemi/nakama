// @vitest-environment node
import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const tokensCss = readFileSync(new URL('../src/styles/tokens.css', import.meta.url), 'utf8');

type Rgba = [number, number, number, number];
type Theme = 'light' | 'dark';

/** Splits `a, b` at the top-level comma (colors such as rgba() contain commas too). */
function splitTopLevel(args: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < args.length; i++) {
    const ch = args[i];
    if (ch === '(') depth++;
    else if (ch === ')') depth--;
    else if (ch === ',' && depth === 0) {
      parts.push(args.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(args.slice(start).trim());
  return parts;
}

/** Reads every `--color-*: light-dark(light, dark);` declaration from tokens.css. */
function readTokens(css: string): Record<Theme, Map<string, string>> {
  const themes = { light: new Map<string, string>(), dark: new Map<string, string>() };
  for (const match of css.matchAll(/--color-([a-z0-9-]+):\s*light-dark\((.+)\);/g)) {
    const [, name, args] = match;
    const [light, dark] = splitTopLevel(args!);
    themes.light.set(name!, light!);
    themes.dark.set(name!, dark!);
  }
  return themes;
}

function parseColor(value: string): Rgba {
  const hex = /^#([0-9a-f]{6})$/i.exec(value);
  if (hex) {
    const n = Number.parseInt(hex[1]!, 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const rgba = /^rgba?\(([^)]+)\)$/i.exec(value);
  if (rgba) {
    const [r, g, b, a = 1] = rgba[1]!.split(',').map((part) => Number(part.trim()));
    return [r!, g!, b!, a];
  }
  throw new Error(`unsupported color: ${value}`);
}

/** Composites a possibly translucent color over an opaque one. */
function over([r, g, b, a]: Rgba, [br, bg, bb]: Rgba): Rgba {
  return [r * a + br * (1 - a), g * a + bg * (1 - a), b * a + bb * (1 - a), 1];
}

/** One sRGB channel, linearised for WCAG 2 relative luminance. */
function linear(c: number): number {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

/** WCAG 2 relative luminance. */
function luminance([r, g, b]: Rgba): number {
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG 2 contrast ratio between two opaque colors. */
function contrast(a: Rgba, b: Rgba): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

const tokens = readTokens(tokensCss);

/** Reads every `--shiki-token-*: light-dark(light, dark);` declaration: code colours. */
function readCodeTokens(css: string): Record<Theme, Map<string, string>> {
  const themes = { light: new Map<string, string>(), dark: new Map<string, string>() };
  for (const match of css.matchAll(/--shiki-token-([a-z-]+):\s*light-dark\((.+)\);/g)) {
    const [, name, args] = match;
    const [light, dark] = splitTopLevel(args!);
    themes.light.set(name!, light!);
    themes.dark.set(name!, dark!);
  }
  return themes;
}

const codeTokens = readCodeTokens(tokensCss);

/** The token colours Shiki's CSS-variables theme reads (ADR 0003). */
const CODE_TOKENS = [
  'keyword',
  'string',
  'string-expression',
  'comment',
  'constant',
  'function',
  'parameter',
  'punctuation',
  'link',
  'inserted',
  'deleted',
  'changed',
];

/** Opaque backgrounds text sits on directly. */
const SURFACES = ['bg', 'side', 'surface', 'surface-2', 'code-bg', 'btn-bg', 'panel-foot'];
/** Text colors used on those surfaces. */
const TEXT = ['text', 'muted', 'subtle', 'amber', 'blue'];
/**
 * Tinted status backgrounds (pills, the "Needs you" card), the text used on each, and the layers
 * they sit on. The dark tints are translucent, so they are composited over each layer first.
 */
const TINTS: Record<string, string[]> = {
  'amber-bg': ['text', 'muted', 'amber'],
  'blue-bg': ['text', 'muted', 'blue'],
  'idle-bg': ['text', 'muted'],
};
const TINT_LAYERS = ['bg', 'side', 'surface', 'surface-2'];

interface Pair {
  text: string;
  background: string;
  layer?: string;
  label: string;
}

const PAIRS: Pair[] = [
  ...SURFACES.flatMap((background) =>
    TEXT.map((text) => ({ text, background, label: background })),
  ),
  ...Object.entries(TINTS).flatMap(([background, texts]) =>
    TINT_LAYERS.flatMap((layer) =>
      texts.map((text) => ({ text, background, layer, label: `${background} over ${layer}` })),
    ),
  ),
  { text: 'primary-text', background: 'primary-bg', label: 'primary-bg' },
  { text: 'tooltip-text', background: 'tooltip-bg', label: 'tooltip-bg' },
  // Selected filter chips invert: page background as text on a text-colored chip.
  { text: 'bg', background: 'text', label: 'text (selected chip)' },
];

/**
 * Status marks that are not text (the connection and session dots) and the surfaces they sit on:
 * 3:1 non-text contrast (WCAG 1.4.11).
 */
const MARKS = ['green', 'amber', 'blue', 'muted'];
const MARK_SURFACES = ['side', 'bg', 'surface', 'surface-2'];
/** Where highlighted code shows: code blocks, and a tool call's row (CNV-7). */
const CODE_SURFACES = ['code-bg', 'surface', 'surface-2'];

function color(theme: Theme, name: string): Rgba {
  const value = tokens[theme].get(name);
  if (!value) throw new Error(`--color-${name} is missing from tokens.css`);
  return parseColor(value);
}

describe('design tokens', () => {
  it('define every token from the design canvas in both themes', () => {
    const expected = [
      'bg',
      'side',
      'surface',
      'surface-2',
      'border',
      'track',
      'code-bg',
      'panel-foot',
      'text',
      'muted',
      'subtle',
      'amber',
      'amber-bg',
      'amber-border',
      'blue',
      'blue-bg',
      'idle-bg',
      'primary-bg',
      'primary-text',
      'btn-bg',
      'tooltip-bg',
      'tooltip-text',
      'tooltip-border',
      'green',
    ];
    for (const theme of ['light', 'dark'] as const) {
      expect([...tokens[theme].keys()].toSorted()).toEqual(expected.toSorted());
    }
  });

  it('keep subtle off the status tints, where it falls under 4.5:1', () => {
    // Documents the rule in tokens.css: dark subtle on amber-bg over a surface card is 4.499:1.
    const tint = over(color('dark', 'amber-bg'), color('dark', 'surface'));
    expect(contrast(color('dark', 'subtle'), tint)).toBeLessThan(4.5);
  });

  it('computes WCAG contrast correctly', () => {
    expect(contrast(parseColor('#000000'), parseColor('#ffffff'))).toBeCloseTo(21, 5);
    expect(contrast(parseColor('#777777'), parseColor('#ffffff'))).toBeCloseTo(4.48, 2);
  });

  it('define every code colour in both themes', () => {
    for (const theme of ['light', 'dark'] as const) {
      expect([...codeTokens[theme].keys()].toSorted()).toEqual(CODE_TOKENS.toSorted());
    }
  });

  for (const theme of ['light', 'dark'] as const) {
    describe(`${theme} theme`, () => {
      // Code blocks sit on code-bg; a tool call's highlighted command line on its row, a surface
      // card that turns surface-2 under the pointer (CNV-7).
      it.each(CODE_TOKENS.flatMap((name) => CODE_SURFACES.map((surface) => ({ name, surface }))))(
        'code colour $name on $surface meets 4.5:1',
        ({ name, surface }) => {
          const value = codeTokens[theme].get(name);
          if (!value) throw new Error(`--shiki-token-${name} is missing from tokens.css`);
          expect(contrast(parseColor(value), color(theme, surface))).toBeGreaterThanOrEqual(4.5);
        },
      );

      it.each(MARKS.flatMap((mark) => MARK_SURFACES.map((surface) => ({ mark, surface }))))(
        '$mark marks on $surface meet 3:1',
        ({ mark, surface }) => {
          expect(contrast(color(theme, mark), color(theme, surface))).toBeGreaterThanOrEqual(3);
        },
      );

      it.each(PAIRS)('$text on $label meets 4.5:1', ({ text, background, layer }) => {
        const bg = layer
          ? over(color(theme, background), color(theme, layer))
          : color(theme, background);
        expect(bg[3], `--color-${background} must be opaque or have a layer`).toBe(1);
        expect(contrast(color(theme, text), bg)).toBeGreaterThanOrEqual(4.5);
      });
    });
  }
});
