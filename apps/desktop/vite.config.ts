import { existsSync, readFileSync, realpathSync } from 'node:fs';

import vue from '@vitejs/plugin-vue';
import { configDefaults, defineConfig } from 'vitest/config';

// Tauri expects a fixed dev port, and the webview is Safari 18-level WebKit (macOS 15).
export default defineConfig({
  plugins: [
    vue({
      // The Vue compiler reads the files that `defineProps<…>()` and `defineEmits<…>()` import types
      // from through TypeScript 6's `ts.sys`. The app's `typescript` is tsrs (ADR 0001), which has
      // no such API, so give it Node's file system instead.
      script: {
        fs: {
          fileExists: existsSync,
          readFile: (file) => readFileSync(file, 'utf8'),
          realpath: realpathSync,
        },
      },
    }),
  ],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  build: {
    target: 'safari18',
    // Never inline fonts as data: URIs: the app's CSP (`default-src 'self'`) refuses them.
    assetsInlineLimit: (file) => (file.endsWith('.woff2') ? false : undefined),
  },
  test: {
    name: 'desktop',
    environment: 'happy-dom',
    // Real-WebKit tests run under vitest.stories.config.ts (`pnpm test:stories`).
    exclude: [...configDefaults.exclude, '**/*.webkit.test.ts'],
  },
});
