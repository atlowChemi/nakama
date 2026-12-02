// @vitest-environment node
// CI runs `pnpm verify` as two jobs: `verify:js` on Linux and `verify:rust` on macOS. This keeps the
// halves equal to the whole, so nothing `pnpm verify` checks locally is missing from CI.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

const repoRoot = join(fileURLToPath(new URL('..', import.meta.url)), '../..');
const workspace = readFileSync(join(repoRoot, 'pnpm-workspace.yaml'), 'utf8');
const ci = readFileSync(join(repoRoot, '.github/workflows/ci.yml'), 'utf8');

/** The `pipelines:` section's lists, by name (on one line, or wrapped by oxfmt over several). */
function pipelines(): Map<string, string[]> {
  const section = /^pipelines:\n((?:[ #].*\n|\n)*)/mu.exec(workspace)?.[1] ?? '';
  return new Map(
    [...section.matchAll(/^ {2}([\w:-]+):\s*\[([^\]]*)\]/gmu)].map(([, name, tasks]) => [
      name!,
      tasks!
        .split(',')
        .map((task) => task.trim())
        .filter(Boolean),
    ]),
  );
}

/** The root package.json's script names. */
function scripts(): string[] {
  const manifest: unknown = JSON.parse(readFileSync(join(repoRoot, 'package.json'), 'utf8'));
  if (typeof manifest !== 'object' || manifest === null || !('scripts' in manifest)) return [];
  const { scripts: all } = manifest;
  return typeof all === 'object' && all !== null ? Object.keys(all) : [];
}

describe('the verify pipelines', () => {
  it('split `verify` into two halves that share no task and leave none out', () => {
    const all = pipelines();
    const whole = all.get('verify') ?? [];
    const js = all.get('verify:js') ?? [];
    const rust = all.get('verify:rust') ?? [];

    expect(whole.length).toBeGreaterThan(0);
    expect(js.filter((task) => rust.includes(task))).toEqual([]);
    expect([...js, ...rust].toSorted()).toEqual(whole.toSorted());
  });

  // `pnpm check` runs one task per tsconfig, so a type error in one project never hides another's;
  // `verify` lists the same tasks itself, so they run alongside the other JavaScript tasks.
  it('type-check every project: `check` is the `check:*` scripts, all of them in `verify`', () => {
    const all = pipelines();
    const checks = scripts().filter((name) => name.startsWith('check:'));

    expect(checks.length).toBeGreaterThan(1);
    expect(all.get('check')?.toSorted()).toEqual(checks.toSorted());
    expect((all.get('verify') ?? []).filter((task) => task.startsWith('check'))).toEqual(
      all.get('check'),
    );
  });

  it('are each run by a CI job', () => {
    expect(ci).toMatch(/run: pnpm verify:js$/mu);
    expect(ci).toMatch(/run: pnpm verify:rust$/mu);
  });

  // The Linux job switches pnpm's Cargo support off with sed, so it installs no Rust toolchain. That
  // job has already rewritten its checkout by the time this runs, so read the committed file.
  it('leave the Cargo switch where the Linux job rewrites it', () => {
    const committed = execFileSync('git', ['show', 'HEAD:pnpm-workspace.yaml'], {
      cwd: repoRoot,
      encoding: 'utf8',
    });

    expect(committed).toMatch(/^cargo:\n {2}enabled: true$/mu);
    expect(ci).toContain(
      "sed -i '/^cargo:$/{n;s/^  enabled: true$/  enabled: false/}' pnpm-workspace.yaml",
    );
  });
});
