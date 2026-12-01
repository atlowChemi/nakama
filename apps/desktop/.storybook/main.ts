import type { StorybookConfig } from '@storybook/vue3-vite';

/**
 * The component workbench (SHL-8): `pnpm storybook` serves it on port 6006 (never 1420, where
 * `pnpm tauri dev` runs), and `pnpm test:stories` runs every story as a test in WebKit
 * (vitest.stories.config.ts). The builder reads the app's own vite.config.ts, so components compile
 * exactly as in the app.
 */
const config: StorybookConfig = {
  // The app's screens, and the design system's components (`@nakama/ui`, ADR 0002).
  stories: ['../src/**/*.stories.ts', '../../../packages/ui/src/**/*.stories.ts'],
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
