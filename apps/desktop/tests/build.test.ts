// @vitest-environment node
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

import { build } from 'vite';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';

const appRoot = fileURLToPath(new URL('..', import.meta.url));

/** Remote URLs where the webview would fetch a script, stylesheet or font. */
const REMOTE_LOADS = [
  /<script[^>]*\ssrc\s*=\s*["']?(?:https?:)?\/\//i,
  /<link[^>]*\shref\s*=\s*["']?(?:https?:)?\/\//i,
  /url\(\s*["']?(?:https?:)?\/\//i,
  /@import\s+(?:url\()?\s*["']?(?:https?:)?\/\//i,
  /\bimport\s*\(\s*["'`](?:https?:)?\/\//i,
  /\bfrom\s*["'](?:https?:)?\/\//i,
  /\bimport\s*["'](?:https?:)?\/\//i,
  /\bimportScripts\s*\(\s*["'`](?:https?:)?\/\//i,
];

let outDir: string;
let files: string[];

/** Reads files from the build output, by path relative to it. */
function readAll(paths: string[]): Promise<string[]> {
  return Promise.all(paths.map((file) => readFile(join(outDir, file), 'utf8')));
}

async function listFiles(dir: string): Promise<string[]> {
  const entries = await readdir(dir, { withFileTypes: true, recursive: true });
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => relative(outDir, join(entry.parentPath, entry.name)));
}

beforeAll(async () => {
  outDir = await mkdtemp(join(tmpdir(), 'nakama-build-'));
  await build({ root: appRoot, logLevel: 'silent', build: { outDir, emptyOutDir: true } });
  files = await listFiles(outDir);
}, 120_000);

afterAll(async () => {
  await rm(outDir, { recursive: true, force: true });
});

describe('built app', () => {
  it('loads no font, script or stylesheet from the network', async () => {
    const text = files.filter((file) => /\.(html|js|css)$/.test(file));
    expect(text.length).toBeGreaterThan(0);
    const contents = await readAll(text);
    text.forEach((file, i) => {
      for (const pattern of REMOTE_LOADS) {
        expect(contents[i], `${file} matches ${pattern}`).not.toMatch(pattern);
      }
    });
  });

  it('bundles Inter and JetBrains Mono as local font files', async () => {
    const fonts = files.filter((file) => file.endsWith('.woff2'));
    expect(fonts.some((file) => file.includes('inter-latin-wght-normal'))).toBe(true);
    expect(fonts.some((file) => file.includes('jetbrains-mono-latin-wght-normal'))).toBe(true);

    const css = files.filter((file) => file.endsWith('.css'));
    const content = (await readAll(css)).join('\n');
    // The CSP (`default-src 'self'`) refuses fonts inlined as data: URIs.
    expect(content).not.toMatch(/url\(\s*["']?data:(?:font|application\/(?:x-)?font)/i);
    for (const [, url] of content.matchAll(/url\(\s*["']?([^"')]+\.woff2)/g)) {
      expect(files, `${url} is in the build`).toContain(url!.replace(/^\//, ''));
    }
  });

  it('builds the menu bar popover’s page beside the window’s', () => {
    expect(files).toEqual(expect.arrayContaining(['index.html', 'popover.html']));
  });

  it('ships the fonts’ OFL licence notices', async () => {
    const licenses = ['licenses/Inter-OFL.txt', 'licenses/JetBrainsMono-OFL.txt'];
    expect(files).toEqual(expect.arrayContaining(licenses));
    for (const text of await readAll(licenses)) {
      expect(text).toContain('SIL Open Font License');
    }
  });
});
