// @vitest-environment node
import { readdirSync, readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const folder = new URL('./', import.meta.url);

/** A folder's own source files, everything but tests and stories, as paths from `src/`. */
function sourcesIn(name: string): string[] {
  return readdirSync(new URL(`../${name}/`, import.meta.url))
    .filter((file) => /\.(ts|vue)$/u.test(file) && !/\.(test|stories)\.ts$/u.test(file))
    .map((file) => `${name}/${file}`);
}

/** The renderer's own files. */
const sources = sourcesIn('markdown').map((path) => path.slice('markdown/'.length));
/** Every file that draws agent output: the renderer's, and the conversation components'. */
const drawing = [...sourcesIn('markdown'), ...sourcesIn('conversation')];

/** A source file's text, by its path from `src/`, or from `markdown/` for {@link sources}. */
function sourceOf(name: string): string {
  const path = name.includes('/') ? `../${name}` : name;
  return readFileSync(new URL(path, folder), 'utf8');
}

describe('markdown and highlighting code', () => {
  it.each(drawing)('%s inserts no markup from strings', (name) => {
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
