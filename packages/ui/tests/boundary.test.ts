// @vitest-environment node
// ADR 0002: @nakama/ui never imports the app or Tauri. oxlint enforces it with `no-restricted-imports`
// scoped to packages/ui (.oxlintrc.json `overrides`). This lints a fixture with that rule exactly as
// configured, in a copy of the tree outside the repo, so `pnpm lint` running alongside never sees it.
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, describe, expect, it } from 'vitest';

const repoRoot = join(fileURLToPath(new URL('.', import.meta.url)), '..', '..', '..');
const oxlint = join(repoRoot, 'node_modules', '.bin', 'oxlint');
const fixture = readFileSync(new URL('fixtures/forbidden-imports.txt', import.meta.url), 'utf8');

/** The repo's config with only what this rule needs: its plugins and overrides, no type info. */
function boundaryConfig(): Record<string, unknown> {
  const config: unknown = JSON.parse(readFileSync(join(repoRoot, '.oxlintrc.json'), 'utf8'));
  if (typeof config !== 'object' || config === null) throw new TypeError('.oxlintrc.json');
  return Object.fromEntries(
    Object.entries(config).filter(([key]) => key === 'plugins' || key === 'overrides'),
  );
}

/** What a failed `execFileSync` printed on stdout. */
function stdoutOf(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'stdout' in error) {
    const { stdout } = error;
    if (typeof stdout === 'string') return stdout;
  }
  throw error;
}

const scratch = mkdtempSync(join(tmpdir(), 'nakama-ui-boundary-'));
afterAll(() => {
  rmSync(scratch, { recursive: true, force: true });
});

/** The `no-restricted-imports` findings for `source` saved at `path` (relative to the repo). */
function restricted(path: string, source: string): string[] {
  const file = join(scratch, path);
  mkdirSync(join(file, '..'), { recursive: true });
  writeFileSync(file, source);
  writeFileSync(join(scratch, '.oxlintrc.json'), JSON.stringify(boundaryConfig()));
  let output: string;
  try {
    output = execFileSync(oxlint, ['--format', 'unix', path], { cwd: scratch, encoding: 'utf8' });
  } catch (error) {
    // oxlint exits 1 when it finds errors; its report is still on stdout.
    output = stdoutOf(error);
  }
  return output
    .split('\n')
    .filter((line) => line.includes('no-restricted-imports'))
    .map((line) => /'([^']+)' import is restricted/u.exec(line)?.[1] ?? line);
}

describe('the @nakama/ui import boundary', () => {
  it('refuses Tauri and the app, by package name and by relative path', () => {
    expect(restricted('packages/ui/src/probe.ts', fixture)).toEqual([
      '@tauri-apps/api/core',
      '@tauri-apps/api/mocks',
      '@nakama/desktop',
      '@nakama/desktop/src/bindings',
      '../../../apps/desktop/src/shell/router',
      '../../bindings',
    ]);
  });

  it('allows the same imports outside the package', () => {
    expect(restricted('apps/desktop/src/probe.ts', fixture)).toEqual([]);
  });
});
