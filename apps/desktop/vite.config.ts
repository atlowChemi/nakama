import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vitest/config';

// Tauri expects a fixed dev port, and the webview is Safari 18-level WebKit (macOS 15).
export default defineConfig({
  plugins: [vue()],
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
  },
  test: {
    environment: 'happy-dom',
  },
});
