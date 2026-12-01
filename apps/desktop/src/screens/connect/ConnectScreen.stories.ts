import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';

import type { Review } from '../../bindings';
import { fakeBackend } from '../../test-utils/backend';
import { smallHitAreas } from '../../test-utils/layout';
import ConnectScreen from './ConnectScreen.vue';
import { connectReview, DEV_WARNING, status } from './fixtures';

/** Waits for the review to load, then checks every control's hit area (Q31). */
async function expectLoadedWithHitAreas(canvas: HTMLElement): Promise<void> {
  await waitFor(() => expect(canvas.querySelector('[data-test="connect"]')).toBeEnabled());
  await expect(smallHitAreas(canvas)).toEqual([]);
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
    await expectLoadedWithHitAreas(canvasElement);
  },
};

/** settings.json selected: Nakama's lines among the user's own, unchanged runs folded. */
export const SettingsFile: Story = {
  play: async ({ canvasElement }) => {
    await expectLoadedWithHitAreas(canvasElement);
    const files = canvasElement.querySelectorAll<HTMLElement>('[data-test="file"]');
    const settings = [...files].find((file) => file.textContent?.includes('settings.json'));
    if (!settings) throw new Error('no settings.json in the review');
    await userEvent.click(settings);
    await waitFor(() =>
      expect(canvasElement.querySelector('[data-test="diff-fold"]')).not.toBeNull(),
    );
    await expect(smallHitAreas(canvasElement)).toEqual([]);
  },
};

/** A development build pointed at the real home warns before anything else. */
export const DevelopmentBuild: Story = {
  beforeEach: () => fakeBackend({ review: review({ dev_warning: DEV_WARNING }) }),
  play: async ({ canvasElement }) => {
    await expectLoadedWithHitAreas(canvasElement);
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
