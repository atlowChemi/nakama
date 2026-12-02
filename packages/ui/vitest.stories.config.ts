import { join } from 'node:path';

import { storybookTest } from '@storybook/addon-vitest/vitest-plugin';
import { playwright } from '@vitest/browser-playwright';
import { defineConfig, mergeConfig } from 'vitest/config';

import ui from './vite.config.ts';

/**
 * Stories as tests in real WebKit (SHL-8), the engine behind the app's WKWebView, through Vitest's
 * browser mode and Playwright: this package's stories and the app's screen stories (see
 * .storybook/main.ts). `pnpm test:stories` runs it; it is apart from the root vitest.config.ts, so
 * `pnpm test:js` stays on happy-dom and needs no browser.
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

// The package's Vite config (the Vue plugin), without its happy-dom test options.
const { test: _happyDom, ...vite } = ui;

export default mergeConfig(
  vite,
  defineConfig({
    // Paths resolve from here, wherever the run starts (`pnpm test:stories` runs at the root).
    root: import.meta.dirname,
    // Bundled up front: optimizing one mid-run reloads the page under a running test. The app's
    // stories bring dependencies this package does not have (vue-router, Tauri's mocks), so
    // rather than name them here, the scan starts from every story file and resolves each import
    // from the file that makes it.
    optimizeDeps: {
      entries: [
        join(import.meta.dirname, 'src/**/*.{stories,webkit.test}.ts'),
        join(import.meta.dirname, '../../apps/desktop/src/**/*.stories.ts'),
      ],
      include: ['vue', '@vue/test-utils', '@floating-ui/dom'],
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
          test: {
            name: `stories:${theme}`,
            // Stories come from this package and from the app (.storybook/main.ts): look for them
            // from the repo's root.
            dir: join(import.meta.dirname, '..', '..'),
            browser: webkit(),
          },
        })),
        {
          extends: true,
          test: {
            name: 'webkit',
            // The app's too: its Vite config leaves them out of the happy-dom run, so they would
            // otherwise never run anywhere.
            include: ['src/**/*.webkit.test.ts', '../../apps/desktop/src/**/*.webkit.test.ts'],
            // Real styles: component CSS is what these tests look at.
            css: true,
            browser: webkit(),
          },
        },
      ],
    },
  }),
);
