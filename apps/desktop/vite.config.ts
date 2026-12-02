import { fileURLToPath } from 'node:url';

import { nakamaVue } from '@nakama/ui/vue-plugin';
import { configDefaults, defineConfig } from 'vitest/config';

// Tauri expects a fixed dev port, and the webview is Safari 26-level WebKit (macOS 26).
export default defineConfig({
  plugins: [nakamaVue()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  build: {
    target: 'safari26',
    // Never inline fonts as data: URIs: the app's CSP (`default-src 'self'`) refuses them.
    assetsInlineLimit: (file) => (file.endsWith('.woff2') ? false : undefined),
    rolldownOptions: {
      // Two pages: the window, and the menu bar popover (its own window, `popover` in
      // tauri.conf.json).
      input: {
        main: fileURLToPath(new URL('index.html', import.meta.url)),
        popover: fileURLToPath(new URL('popover.html', import.meta.url)),
      },
    },
  },
  test: {
    name: 'desktop',
    environment: 'happy-dom',
    // Real-WebKit tests run under vitest.stories.config.ts (`pnpm test:stories`).
    exclude: [...configDefaults.exclude, '**/*.webkit.test.ts'],
  },
});
