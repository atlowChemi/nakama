import { extendedHitAreaProblems, LOAD_MARGIN_MS, settled } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';

import type { Review } from '../../bindings';
import { fakeBackend } from '../../test-utils/backend';
import ConnectScreen from './ConnectScreen.vue';
import { connectReview, DEV_WARNING, status } from './fixtures';

/** Waits for the review to load. */
async function loaded(canvas: HTMLElement): Promise<void> {
  await waitFor(() => expect(canvas.querySelector('[data-test="connect"]')).toBeEnabled(), {
    timeout: LOAD_MARGIN_MS,
  });
}

function review(changes: Partial<Review>): () => Review {
  return () => ({ ...connectReview(), ...changes });
}

/**
 * The Connect review (INS-3): what Connect adds to Claude Code's settings, file by file, before
 * anything is written. The backend is faked with INS-1's fixture review.
 */
const meta = {
  title: 'Screens/Connect/ConnectScreen',
  component: ConnectScreen,
  beforeEach: () =>
    fakeBackend({
      review: connectReview,
      confirm: () => ({ outcome: 'applied', status: status('connected') }),
    }),
} satisfies Meta<typeof ConnectScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two files change: settings.json gains Nakama's hooks, and its guard script is created. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
  },
};

/** Selects settings.json and waits for its diff, with its unchanged runs folded. */
async function showSettings(canvas: HTMLElement): Promise<void> {
  await loaded(canvas);
  const files = canvas.querySelectorAll<HTMLElement>('[data-test="file"]');
  const settings = [...files].find((file) => file.textContent?.includes('settings.json'));
  if (!settings) throw new Error('no settings.json in the review');
  await userEvent.click(settings);
  await waitFor(() => expect(canvas.querySelector('[data-test="diff-fold"]')).not.toBeNull(), {
    timeout: LOAD_MARGIN_MS,
  });
}

/**
 * settings.json selected: Nakama's lines among the user's own, unchanged runs folded. Its folds,
 * the first and the last row, keep their drawn height with a 44 px hit area (Q31, #203).
 */
export const SettingsFile: Story = {
  play: async ({ canvasElement }) => {
    await showSettings(canvasElement);
    const folds = [...canvasElement.querySelectorAll<HTMLElement>('.diff-fold')];
    await expect(folds).toHaveLength(2);
    await settled();
    await expect(extendedHitAreaProblems(folds)).toEqual([]);
  },
};

/** An unchanged run unfolded. */
export const SettingsFileUnfolded: Story = {
  play: async ({ canvasElement }) => {
    await showSettings(canvasElement);
    const fold = canvasElement.querySelector<HTMLElement>('[data-test="diff-fold"] button');
    if (!fold) throw new Error('no folded run');
    await userEvent.click(fold);
    await expect(fold).toHaveAttribute('aria-expanded', 'true');
  },
};

/** The plan names the oldest Claude Code that reads these settings, and where it was found. */
export const PlannedFor: Story = {
  beforeEach: () =>
    fakeBackend({
      review: review({ planned_for: { version: '2.1.331', source: 'Claude Desktop' } }),
    }),
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    await expect(canvasElement.querySelector('[data-test="planned-for"]')).toHaveTextContent(
      'For Claude Code 2.1.331 (Claude Desktop)',
    );
  },
};

/** A development build pointed at the real home warns before anything else. */
export const DevelopmentBuild: Story = {
  beforeEach: () => fakeBackend({ review: review({ dev_warning: DEV_WARNING }) }),
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
  },
};

/** Claude Code is not installed yet: Connect creates its settings folder. */
export const NotInstalled: Story = {
  beforeEach: () => fakeBackend({ review: review({ installed: false }) }),
};

/** Already connected: nothing to write, so the only button closes. */
export const NothingToChange: Story = {
  beforeEach: () =>
    fakeBackend({ review: review({ empty: true, files: [], added: 0, removed: 0 }) }),
};

/** Nakama's hooks are in the files but unrecorded: Connect records them, changing no file. */
export const RecordsOnly: Story = {
  beforeEach: () => fakeBackend({ review: review({ files: [], added: 0, removed: 0 }) }),
};

/** A setting stops Claude Code from running hooks, so Connect writes nothing. */
export const HooksBlocked: Story = {
  beforeEach: () =>
    fakeBackend({
      previewError: {
        kind: 'hooks_blocked',
        message: 'disableAllHooks is set in ~/.claude/settings.json.',
        path: '~/.claude/settings.json',
      },
    }),
};

/** Nakama runs from the disk image: Connect waits until it is in Applications. */
export const TemporaryLocation: Story = {
  beforeEach: () =>
    fakeBackend({
      previewError: {
        kind: 'temporary_location',
        message: 'Nakama runs from a disk image.',
        path: null,
      },
    }),
};

/** Reading the settings. */
export const Loading: Story = {
  beforeEach: () => fakeBackend({ pending: ['installer_preview'] }),
};
