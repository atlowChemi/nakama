import { configDefaults, defineConfig } from 'vitest/config';

import { nakamaVue } from './vue-plugin.ts';

// The package's own tests, one project of the root `vitest run` (`pnpm test:js`). Real-WebKit
// tests (`*.webkit.test.ts`) run under the story tests instead.
export default defineConfig({
  plugins: [nakamaVue()],
  test: {
    name: 'ui',
    environment: 'happy-dom',
    exclude: [...configDefaults.exclude, '**/*.webkit.test.ts'],
  },
});
