import { defineConfig } from 'vitest/config';

// One `vitest run` for the whole workspace (`pnpm run test:js`). Every folder under `apps/` and
// `packages/` is a project with its own Vite or Vitest config and a `test.name`; run one with
// `pnpm exec vitest run --project <name>`.
export default defineConfig({
  test: {
    projects: ['apps/*', 'packages/*'],
  },
});
