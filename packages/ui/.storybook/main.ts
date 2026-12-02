import { join } from 'node:path';

import type { StorybookConfig } from '@storybook/vue3-vite';

/** The app, whose screen stories the workbench shows beside the package's (ADR 0002). */
const APP = join(import.meta.dirname, '..', '..', '..', 'apps', 'desktop');

/**
 * The component workbench (SHL-8): `pnpm storybook` serves it on port 6006 (never 1420, where
 * `pnpm tauri dev` runs), and `pnpm test:stories` runs every story as a test in WebKit
 * (vitest.stories.config.ts). It lives in @nakama/ui, where generic pieces are built, and also
 * shows the app's screen stories; the builder uses this package's vite.config.ts, whose Vue plugin
 * is the app's too (`@nakama/ui/vue-plugin`).
 *
 * This file and `previewAnnotations` are the one place the package looks into the app: tooling, not
 * source. Nothing under packages/ui/src imports the app (ADR 0002, enforced by oxlint).
 */
const config: StorybookConfig = {
  // The design system's components, and the app's screens.
  // Relative to this folder: the Vitest plugin joins them onto it.
  stories: ['../src/**/*.stories.ts', '../../../apps/desktop/src/**/*.stories.ts'],
  // The app's routes, for its screen stories that ask for them (apps/desktop/.storybook/preview.ts),
  // after this package's own preview.
  previewAnnotations: (entries = []) => [...entries, join(APP, '.storybook', 'preview.ts')],
  addons: ['@storybook/addon-a11y', '@storybook/addon-vitest'],
  framework: {
    name: '@storybook/vue3-vite',
    // Prop tables need vue-component-meta, which runs the TypeScript compiler API; the app's
    // `typescript` is tsrs (ADR 0001). Stories are the documentation.
    options: { docgen: false },
  },
  // No telemetry, and no "what's new" fetched from storybook.js.org: the workbench stays local.
  core: { disableTelemetry: true, disableWhatsNewNotifications: true },
};

export default config;
