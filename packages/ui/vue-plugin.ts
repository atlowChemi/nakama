import { existsSync, readFileSync, realpathSync } from 'node:fs';

import vue from '@vitejs/plugin-vue';
import type { PluginOption } from 'vite';

/**
 * The Vue plugin as Nakama configures it, for every Vite and Vitest config that compiles its
 * components (the app's, this package's, the story tests').
 *
 * The Vue compiler reads the files that `defineProps<…>()` and `defineEmits<…>()` import types from
 * through TypeScript 6's `ts.sys`. The repo's `typescript` is tsrs (ADR 0001), which has no such
 * API, so it gets Node's file system instead.
 */
export function nakamaVue(): PluginOption {
  return vue({
    script: {
      fs: {
        fileExists: existsSync,
        readFile: (file) => readFileSync(file, 'utf8'),
        realpath: realpathSync,
      },
    },
  });
}
