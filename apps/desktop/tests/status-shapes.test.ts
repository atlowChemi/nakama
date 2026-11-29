// @vitest-environment node
// PRD 06 AC-8: each status has its own dot shape, distinct with color taken away (grayscale).
// The shapes live in StatusDot.vue's scoped styles; this reads them from source, because Vitest
// stubs component CSS and happy-dom lays nothing out.
import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import { STATUS_APPEARANCE } from '../src/components/status/status';

const source = readFileSync(
  new URL('../src/components/status/StatusDot.vue', import.meta.url),
  'utf8',
);
const css = /<style scoped>([\s\S]*?)<\/style>/.exec(source)?.[1] ?? '';

interface Rule {
  selector: string;
  declarations: string[];
  media?: string;
}

function declarations(body: string): string[] {
  return body
    .split(';')
    .map((part) => part.trim().replaceAll(/\s+/g, ' '))
    .filter(Boolean);
}

/** A small parser for the flat rules and @media blocks StatusDot uses (no nesting). */
function parseRules(text: string): Rule[] {
  const rules: Rule[] = [];
  const withoutComments = text.replaceAll(/\/\*[\s\S]*?\*\//g, '');
  const blocks = /(@media[^{]+)\{((?:[^{}]*\{[^{}]*\})*)\s*\}|([^{}@]+)\{([^{}]*)\}/g;
  for (const [, media, mediaBody, selector, body] of withoutComments.matchAll(blocks)) {
    if (media && mediaBody) {
      for (const inner of mediaBody.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
        rules.push({
          selector: inner[1]!.trim(),
          declarations: declarations(inner[2]!),
          media: media.trim(),
        });
      }
    } else if (selector && body) {
      rules.push({ selector: selector.trim(), declarations: declarations(body) });
    }
  }
  return rules;
}

const rules = parseRules(css);

/** The class names a set of rules selects on. */
function classNames(selected: Rule[]): Set<string> {
  return new Set(
    selected.flatMap((rule) => [...rule.selector.matchAll(/\.([\w-]+)/g)].map((m) => m[1]!)),
  );
}

/** Everything that draws a shape's dot, outside media queries, in source order. */
function shapeDeclarations(shape: string): string[] {
  const own = new RegExp(`\\.dot--${shape}(?![\\w-])`);
  return rules
    .filter((rule) => !rule.media && own.test(rule.selector))
    .flatMap((rule) =>
      rule.declarations.map((d) => `${rule.selector.replace(own, '').trim() || '&'} ${d}`),
    );
}

/** Takes color away: every color a shape could use becomes one gray. */
function grayscale(declaration: string): string {
  return declaration.replaceAll(/var\(--color-[\w-]+\)|#[0-9a-f]{3,8}\b|rgba?\([^)]*\)/gi, 'gray');
}

const shapes = Object.values(STATUS_APPEARANCE).map((appearance) => appearance.shape);

describe('status dot shapes', () => {
  it('parses the dot styles', () => {
    expect(rules.length).toBeGreaterThan(5);
  });

  it('draw with currentColor only, so the tone classes alone set the color', () => {
    for (const shape of shapes) {
      for (const declaration of shapeDeclarations(shape)) {
        expect(`${shape}: ${declaration}`).not.toMatch(/--color-|#[0-9a-f]{3,8}\b|rgba?\(/i);
      }
    }
  });

  it('differ from each other in grayscale', () => {
    const signatures = Object.fromEntries(
      Object.entries(STATUS_APPEARANCE).map(([status, { shape }]) => [
        status,
        shapeDeclarations(shape).map(grayscale),
      ]),
    );
    const unstyled = Object.keys(signatures).filter((status) => signatures[status]!.length === 0);
    expect(unstyled).toEqual([]);
    const distinct = new Set(Object.values(signatures).map((signature) => signature.join('; ')));
    expect(distinct.size).toBe(shapes.length);

    expect(signatures).toMatchInlineSnapshot(`
      {
        "ended": [
          "& height: 2px",
          "& border-radius: 1px",
          "& background: currentColor",
        ],
        "idle": [
          "& border: 1.5px solid currentColor",
        ],
        "needs_you": [
          "& background: currentColor",
        ],
        "unread": [
          "& border: 1.5px solid currentColor",
          "::after position: absolute",
          "::after inset: 1px",
          "::after border-radius: inherit",
          "::after background: currentColor",
          "::after content: ''",
        ],
        "working": [
          "& border: 2px solid currentColor",
          "& border-right-color: transparent",
          "& animation: dot-spin 0.9s linear infinite",
        ],
      }
    `);
  });

  it('stop the Working spinner when the Mac asks for reduced motion', () => {
    expect(shapeDeclarations('spinning-ring')).toContain(
      '& animation: dot-spin 0.9s linear infinite',
    );
    const reduced = rules.filter(
      (rule) =>
        rule.media === '@media (prefers-reduced-motion: reduce)' &&
        rule.selector === '.dot--spinning-ring',
    );
    expect(reduced.flatMap((rule) => rule.declarations)).toContain('animation: none');
  });

  it('animate no other shape', () => {
    for (const shape of shapes.filter((s) => s !== 'spinning-ring')) {
      expect(`${shape}: ${shapeDeclarations(shape).join(';')}`).not.toMatch(/animation|transition/);
    }
  });
});

const pillSource = readFileSync(
  new URL('../src/components/status/StatusPill.vue', import.meta.url),
  'utf8',
);
const pillRules = parseRules(/<style scoped>([\s\S]*?)<\/style>/.exec(pillSource)?.[1] ?? '');

/** The classes that rules setting a color select on. */
function coloredClasses(selected: Rule[]): Set<string> {
  return classNames(
    selected.filter((rule) => rule.declarations.some((d) => d.startsWith('color:'))),
  );
}

describe('status tones', () => {
  // A tone without its rules would render an uncolored pill or dot.
  it('each have a dot color rule and a pill color rule', () => {
    const dotColored = coloredClasses(rules);
    const pillColored = coloredClasses(pillRules);
    const missing: string[] = [];
    for (const { tone } of Object.values(STATUS_APPEARANCE)) {
      if (!dotColored.has(`dot-tone--${tone}`)) missing.push(`.dot-tone--${tone}`);
      if (!pillColored.has(`pill--${tone}`)) missing.push(`.pill--${tone}`);
    }

    expect(missing).toEqual([]);
  });
});

describe('StatusPill styles', () => {
  // Vue gives a child component's root element the parent's scope attribute, so a pill rule whose
  // class the dot also carries would style the dot too (it once hid the Needs you dot).
  it('share no class name with the dot inside the pill', () => {
    const dotClasses = classNames(rules);
    const shared = [...classNames(pillRules)].filter((name) => dotClasses.has(name));

    expect(shared).toEqual([]);
  });
});
