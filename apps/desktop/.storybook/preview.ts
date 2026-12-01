import { setup } from '@storybook/vue3-vite';
import { createMemoryHistory } from 'vue-router';

import { createAppRouter } from '../src/shell/router';

/**
 * The app's part of the workbench's preview (ADR 0002). Storybook runs from packages/ui, whose
 * preview sets the theme, the frame and the checks; this adds what the app's screen stories need
 * and the package must not import: the app's routes, in memory, for the sidebar's links.
 * packages/ui/.storybook/main.ts loads it.
 */
setup((app) => {
  app.use(createAppRouter(createMemoryHistory()));
});
