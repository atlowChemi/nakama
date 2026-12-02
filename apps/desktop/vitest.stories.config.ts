import { join } from 'node:path';

import { storybookTest } from '@storybook/addon-vitest/vitest-plugin';
import { playwright } from '@vitest/browser-playwright';
import { defineConfig, mergeConfig } from 'vitest/config';

import app from './vite.config.ts';

/**
 * Stories as tests in real WebKit (SHL-8), the engine behind the app's WKWebView, through Vitest's
 * browser mode and Playwright. `pnpm test:stories` runs it; it is apart from the root
 * vitest.config.ts, so `pnpm test:js` stays on happy-dom and needs no browser.
 *
 * Every story runs twice, once per theme: each project pins the toolbar's theme. A story passes
 * when it renders, its play function passes, and axe finds nothing (`a11y.test: 'error'` in
 * .storybook/preview.ts). `webkit` runs the plain `*.webkit.test.ts` files: checks that need a
 * real browser but are not stories (screenshots).
 */
function webkit() {
  return {
    enabled: true,
    headless: true,
    provider: playwright(),
    instances: [{ browser: 'webkit' as const }],
    screenshotFailures: false,
    // A desktop window, wide enough for Home's three columns beside nothing else.
    viewport: { width: 1280, height: 800 },
  };
}

// The app's Vite config (plugins, build target), without its happy-dom test options.
const { test: _happyDom, ...vite } = app;

export default mergeConfig(
  vite,
  defineConfig({
    // Paths resolve from here, wherever the run starts (`pnpm test:stories` runs at the root).
    root: import.meta.dirname,
    // Bundled up front: optimizing one mid-run reloads the page under a running test.
    optimizeDeps: {
      include: [
        'vue',
        'vue-router',
        '@vue/test-utils',
        '@tauri-apps/api/mocks',
        '@floating-ui/dom',
      ],
    },
    test: {
      // A story's waits each allow for a loaded runner (LOAD_MARGIN_MS in test-utils/layout.ts), so
      // a story with several of them needs more than Vitest's 5 s default.
      testTimeout: 30_000,
      // Vitest's own server for the browser; never 1420, which `pnpm tauri dev` holds.
      api: { port: 63315, strictPort: false },
      projects: [
        ...(['light', 'dark'] as const).map((theme) => ({
          extends: true,
          plugins: [
            storybookTest({
              configDir: join(import.meta.dirname, '.storybook'),
              initialGlobals: { theme },
            }),
          ],
          test: { name: `stories:${theme}`, browser: webkit() },
        })),
        {
          extends: true,
          test: {
            name: 'webkit',
            include: ['src/**/*.webkit.test.ts', '../../packages/ui/src/**/*.webkit.test.ts'],
            // Real styles: component CSS is what these tests look at.
            css: true,
            browser: webkit(),
          },
        },
      ],
    },
  }),
);
