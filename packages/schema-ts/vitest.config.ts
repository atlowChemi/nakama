import { defineConfig } from 'vitest/config';

// Type tests only (`*.test-d.ts`): Vitest runs the type checker over them and nothing at runtime.
// The checker is tsrs, the same TypeScript 7 checker `pnpm lint` uses; it prints diagnostics in
// `tsc --noEmit --pretty false` form, which is what Vitest parses. It checks the whole tsconfig
// program, so it also covers `src/index.ts` and `tests/samples.ts`, which oxlint ignores.
export default defineConfig({
  test: {
    name: 'schema-ts',
    typecheck: {
      enabled: true,
      checker: 'tsrs',
      only: true,
      include: ['tests/**/*.test-d.ts'],
    },
  },
});
