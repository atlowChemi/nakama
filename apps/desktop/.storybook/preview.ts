import '../src/styles/index.css';
import './preview.css';
import { type Decorator, type Preview, setup } from '@storybook/vue3-vite';
import { defineComponent, h } from 'vue';
import { createMemoryHistory } from 'vue-router';

import { createAppRouter } from '../src/shell/router';
import { applyTheme, type Theme } from '../src/styles/theme';

// The app's routes, in memory: the sidebar and the session rows link through them.
setup((app) => {
  app.use(createAppRouter(createMemoryHistory()));
});

function themeOf(value: unknown): Theme {
  return value === 'dark' ? 'dark' : 'light';
}

/**
 * Applies the toolbar's theme through the app's own mechanism (`data-theme` on <html>, FND-4) and
 * frames the story. By default the frame is a <main>, as the shell renders screens, so axe's
 * `region` rule holds a story to the same rule as the app: all content inside a landmark. A story
 * that brings its own landmarks (the sidebar, a whole window) sets `parameters.landmark: false`.
 */
const withFrame: Decorator = (story, { globals, parameters }) => {
  applyTheme(themeOf(globals['theme']));
  const tag = parameters['landmark'] === false ? 'div' : 'main';
  const padded = parameters['padded'] !== false;
  return defineComponent({
    name: 'StoryFrame',
    render: () => h(tag, { class: ['sb-frame', { 'sb-frame--padded': padded }] }, [h(story())]),
  });
};

const preview: Preview = {
  decorators: [withFrame],
  globalTypes: {
    theme: {
      description: 'The app theme',
      toolbar: {
        title: 'Theme',
        icon: 'mirror',
        items: [
          { value: 'light', title: 'Light', icon: 'sun' },
          { value: 'dark', title: 'Dark', icon: 'moon' },
        ],
        dynamicTitle: true,
      },
    },
  },
  initialGlobals: { theme: 'light' },
  parameters: {
    // The frame pads the story itself (preview.css), so the canvas keeps no margin of its own.
    layout: 'fullscreen',
    a11y: {
      // A violation fails the story's test (`pnpm test:stories`), not only the panel.
      test: 'error',
      config: {
        rules: [
          // Off by default in the addon; every story renders inside a landmark (see withFrame).
          { id: 'region', enabled: true },
          // Experimental in axe, so off by default: a name that does not start with the visible
          // label breaks voice control (WCAG 2.5.3). As in test-utils/axe.ts.
          { id: 'label-content-name-mismatch', enabled: true },
        ],
      },
    },
  },
};

export default preview;
