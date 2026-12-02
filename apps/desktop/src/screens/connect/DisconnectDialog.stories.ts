import { LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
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

/** Its "Show changes" toggles are under 44 px tall (Q31), tracked in #203. */
const TOGGLES_TOO_SMALL = { hitAreas: { exempt: ['.dialog-toggle'] } };

/** Cancel has focus, so Return never disconnects by accident. */
export const Default: Story = {
  parameters: TOGGLES_TOO_SMALL,
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    await expect(within(canvasElement).getByRole('button', { name: 'Cancel' })).toHaveFocus();
  },
};

/** Every file's changes, shown. The diffs' fold buttons are under 44 px too (#203). */
export const ChangesShown: Story = {
  parameters: { hitAreas: { exempt: ['.dialog-toggle', '.diff-fold'] } },
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    const toggles = within(canvasElement).getAllByRole('button', { name: /^Show changes/ });
    for (const toggle of toggles) {
      // oxlint-disable-next-line no-await-in-loop -- one file at a time
      await userEvent.click(toggle);
      // oxlint-disable-next-line no-await-in-loop -- one file at a time
      await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    }
  },
};

export const DevelopmentBuild: Story = {
  parameters: TOGGLES_TOO_SMALL,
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
