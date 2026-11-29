// @vitest-environment node
import { realpathSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { expect, it } from 'vitest';

const appRoot = fileURLToPath(new URL('..', import.meta.url));
const repoRoot = join(appRoot, '../..');

/** The real path of `<name>/package.json` as Node resolves it from `dir`. */
function manifestPath(dir: string, name: string): string {
  return realpathSync(createRequire(join(dir, 'package.json')).resolve(`${name}/package.json`));
}

// The app's `typescript` is tsrs under an npm alias, which `@vue/content-mapper` loads to parse
// scripts (ADR 0001). pnpm cannot point an alias at a catalog entry, so pnpm-workspace.yaml's
// catalog holds the version twice (`tsrs` and `typescript`); this fails when they drift apart.
it('resolves the app’s `typescript` to the same tsrs package as the root `tsrs`', () => {
  expect(manifestPath(appRoot, 'typescript')).toBe(manifestPath(repoRoot, 'tsrs'));
});
