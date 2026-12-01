// @vitest-environment node
// CI runs `pnpm verify` as two jobs: `verify:js` on Linux and `verify:rust` on macOS. This keeps the
// halves equal to the whole, so nothing `pnpm verify` checks locally is missing from CI.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

const repoRoot = join(fileURLToPath(new URL('..', import.meta.url)), '../..');
const workspace = readFileSync(join(repoRoot, 'pnpm-workspace.yaml'), 'utf8');
const ci = readFileSync(join(repoRoot, '.github/workflows/ci.yml'), 'utf8');

/** The `pipelines:` section's one-line lists, by name. */
function pipelines(): Map<string, string[]> {
  const section = /^pipelines:\n((?:[ #].*\n|\n)*)/mu.exec(workspace)?.[1] ?? '';
  return new Map(
    [...section.matchAll(/^ {2}([\w:-]+): \[(.*)\]$/gmu)].map(([, name, tasks]) => [
      name!,
      tasks!.split(',').map((task) => task.trim()),
    ]),
  );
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

  it('are each run by a CI job', () => {
    expect(ci).toMatch(/run: pnpm verify:js$/mu);
    expect(ci).toMatch(/run: pnpm verify:rust$/mu);
  });

  // The Linux job switches pnpm's Cargo support off with sed, so it installs no Rust toolchain.
  it('leave the Cargo switch where the Linux job rewrites it', () => {
    expect(workspace).toMatch(/^cargo:\n {2}enabled: true$/mu);
  });
});
