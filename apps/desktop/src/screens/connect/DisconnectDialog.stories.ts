import { extendedHitAreaProblems, LOAD_MARGIN_MS, settled } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor, within } from 'storybook/test';

import type { Review } from '../../bindings';
import { fakeBackend } from '../../test-utils/backend';
import DisconnectDialog from './DisconnectDialog.vue';
import { DEV_WARNING, disconnectReview, status } from './fixtures';

function review(changes: Partial<Review>): () => Review {
  return () => ({ ...disconnectReview(), ...changes });
}

/** Waits for the review to load in the dialog. */
async function loaded(canvas: HTMLElement): Promise<void> {
  await waitFor(() => expect(canvas.querySelector('[data-test="disconnect"]')).toBeEnabled(), {
    timeout: LOAD_MARGIN_MS,
  });
}

/**
 * The Disconnect confirmation (INS-3): a modal over the window listing what Disconnect removes,
 * with each file's changes on demand. The backend is faked.
 */
const meta = {
  title: 'Screens/Connect/DisconnectDialog',
  component: DisconnectDialog,
  parameters: { padded: false },
  beforeEach: () =>
    fakeBackend({
      review: disconnectReview,
      confirm: () => ({ outcome: 'applied', status: status('not_connected') }),
    }),
} satisfies Meta<typeof DisconnectDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Cancel has focus, so Return never disconnects by accident. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    await expect(within(canvasElement).getByRole('button', { name: 'Cancel' })).toHaveFocus();
  },
};

/**
 * Every file's changes, shown. The toggles and the diffs' fold buttons keep their drawn height
 * with a 44 px hit area (Q31, #203).
 */
export const ChangesShown: Story = {
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    const toggles = within(canvasElement).getAllByRole('button', { name: /^Show changes/ });
    for (const toggle of toggles) {
      // oxlint-disable-next-line no-await-in-loop -- one file at a time
      await userEvent.click(toggle);
      // oxlint-disable-next-line no-await-in-loop -- one file at a time
      await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    }
    const folds = [...canvasElement.querySelectorAll<HTMLElement>('.diff-fold')];
    await expect(folds).toHaveLength(2);
    await settled();
    await expect(extendedHitAreaProblems([...toggles, ...folds])).toEqual([]);
  },
};

export const DevelopmentBuild: Story = {
  beforeEach: () => fakeBackend({ review: review({ dev_warning: DEV_WARNING }) }),
};

/** Nothing of Nakama's is installed: the only button closes. */
export const NothingToRemove: Story = {
  beforeEach: () =>
    fakeBackend({ review: review({ empty: true, files: [], added: 0, removed: 0 }) }),
};

export const Loading: Story = {
  beforeEach: () => fakeBackend({ pending: ['installer_preview'] }),
};

export const CouldNotRead: Story = {
  beforeEach: () =>
    fakeBackend({
      previewError: {
        kind: 'invalid_json',
        message: '~/.claude/settings.json is not valid JSON.',
        path: '~/.claude/settings.json',
      },
    }),
};
