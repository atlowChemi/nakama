// @vitest-environment node
import { readdirSync, readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const folder = new URL('./', import.meta.url);
/** The renderer's own files: everything here but tests and stories. */
const sources = readdirSync(folder).filter(
  (name) => /\.(ts|vue)$/u.test(name) && !/\.(test|stories)\.ts$/u.test(name),
);

/** A source file's text. */
function sourceOf(name: string): string {
  return readFileSync(new URL(name, folder), 'utf8');
}

describe('markdown and highlighting code', () => {
  it.each(sources)('%s inserts no markup from strings', (name) => {
    expect(sourceOf(name)).not.toMatch(
      /v-html|innerHTML|outerHTML|insertAdjacentHTML|document\.write/u,
    );
  });

  it('only the adapter imports the parser', () => {
    const importers = sources.filter((name) => /from 'markdown-it'/u.test(sourceOf(name)));
    expect(importers).toEqual(['parse.ts']);
  });

  it('only the highlighter module imports Shiki core, and never the shiki package', () => {
    const shikiPackage = sources.filter((name) =>
      /from 'shiki'|import\('shiki'\)/u.test(sourceOf(name)),
    );
    expect(shikiPackage).toEqual([]);
    // Types only elsewhere: they leave nothing in the bundle.
    const shikiCore = sources.filter((name) =>
      /^import (?!type )[^;]*from '@shikijs\/(core|engine)/mu.test(sourceOf(name)),
    );
    expect(shikiCore).toEqual(['shiki.ts']);
  });
});
