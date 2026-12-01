import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor, within } from 'storybook/test';

import type { Review } from '../../bindings';
import { fakeBackend } from '../../test-utils/backend';
import { smallHitAreas } from '../../test-utils/layout';
import DisconnectDialog from './DisconnectDialog.vue';
import { DEV_WARNING, disconnectReview, status } from './fixtures';

function review(changes: Partial<Review>): () => Review {
  return () => ({ ...disconnectReview(), ...changes });
}

/** Waits for the review to load in the dialog. */
async function loaded(canvas: HTMLElement): Promise<void> {
  await waitFor(() => expect(canvas.querySelector('[data-test="disconnect"]')).toBeEnabled());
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
    await expect(smallHitAreas(canvasElement)).toEqual([]);
  },
};

/** A file's changes, shown. */
export const ChangesShown: Story = {
  play: async ({ canvasElement }) => {
    await loaded(canvasElement);
    const [toggle] = within(canvasElement).getAllByRole('button', { name: /^Show changes/ });
    if (!toggle) throw new Error('no file to show');
    await userEvent.click(toggle);
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(smallHitAreas(canvasElement)).toEqual([]);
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
