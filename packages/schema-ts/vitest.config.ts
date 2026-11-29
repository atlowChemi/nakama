import { defineConfig } from 'vitest/config';

// Type tests only (`*.test-d.ts`): Vitest runs the type checker over them and nothing at runtime.
export default defineConfig({
  test: {
    name: 'schema-ts',
    typecheck: {
      enabled: true,
      only: true,
      include: ['tests/**/*.test-d.ts'],
    },
  },
});
