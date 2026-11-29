import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

const read = (path: string): unknown =>
  JSON.parse(readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8'));

function field(value: unknown, key: string): unknown {
  if (typeof value !== 'object' || value === null) return undefined;
  const found: unknown = Reflect.get(value, key);
  return found;
}

/**
 * The installer points the guard script at the `nakama` helper next to the app's binary
 * (`helper_path` in src-tauri/src/installer/mod.rs). In development that is `target/debug/`, so
 * `pnpm tauri dev` must build the helper there before it starts the app, or a Connect made from a
 * dev build would install hooks whose guard finds no helper and drops every event (PRD 05 AC-8).
 */
describe('tauri dev', () => {
  it('builds the nakama helper next to the app before starting', () => {
    const conf = read('../src-tauri/tauri.conf.json');
    const command = field(field(conf, 'build'), 'beforeDevCommand');
    expect(command).toBe('pnpm dev:app');
    const script = field(field(read('../package.json'), 'scripts'), 'dev:app');
    expect(script).toMatch(/^cargo build -p nakama-helper --locked && vite$/u);
  });
});
