import '@nakama/ui/styles/index.css';
import './preview.css';
import { applyTheme, type Theme } from '@nakama/ui/styles/theme';
import { hitAreaProblems, settled } from '@nakama/ui/test-utils/layout';
import { type Decorator, type Preview, setup } from '@storybook/vue3-vite';
import { defineComponent, h } from 'vue';
import { createMemoryHistory } from 'vue-router';

import { createAppRouter } from '../src/shell/router';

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

/**
 * What a story says about hit areas (`parameters.hitAreas`): `false` skips the check (a story with
 * nothing to click, or one that cannot settle, such as a screen that never stops loading), and
 * `{ exempt: [...] }` names controls known to miss 44 px, each with the issue tracking its fix.
 */
function exemptions(value: unknown): readonly string[] | null {
  if (value === false) return null;
  if (typeof value === 'object' && value !== null && 'exempt' in value) {
    const { exempt } = value;
    if (Array.isArray(exempt) && exempt.every((item) => typeof item === 'string')) return exempt;
    throw new TypeError('parameters.hitAreas.exempt must be a list of selectors');
  }
  return [];
}

/**
 * After every story and its play function: Q31's hit areas (see `hitAreaProblems`), on whatever
 * the story ends up showing. Part of `pnpm test:stories`, and of the Interactions panel.
 */
const checkHitAreas: NonNullable<Preview['afterEach']> = async ({ canvasElement, parameters }) => {
  const exempt = exemptions(parameters['hitAreas']);
  if (exempt === null) return;
  await settled();
  const problems = hitAreaProblems(canvasElement, exempt);
  if (problems.length > 0) {
    throw new Error(`Hit areas (Q31):\n${problems.map((problem) => `- ${problem}`).join('\n')}`);
  }
};

const preview: Preview = {
  decorators: [withFrame],
  afterEach: [checkHitAreas],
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
