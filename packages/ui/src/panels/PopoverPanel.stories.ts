import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h } from 'vue';

import { LOAD_MARGIN_MS } from '../test-utils/layout';
import PopoverPanel from './PopoverPanel.vue';

/** A panel that fills a small window, such as the menu bar popover: header, content, footer. */
const meta = {
  title: 'Components/Panels/PopoverPanel',
  component: PopoverPanel,
  args: { title: 'Needs you', count: 3, countLabel: '3 sessions need you' },
} satisfies Meta<typeof PopoverPanel>;

export default meta;
type Story = StoryObj<typeof meta>;
/** What a story's render function gets: the component's props. */
type Args = Parameters<NonNullable<Story['render']>>[0];

function panel(args: Args, height: string, items: number) {
  return {
    setup: () => () =>
      h('div', { style: `width: 380px; height: ${height}` }, [
        h(PopoverPanel, args, {
          aside: () => 'oldest 12m',
          notice: () => h('p', 'A note about everything below.'),
          default: () =>
            h(
              'ul',
              { style: 'margin: 0; padding: 0; list-style: none' },
              Array.from({ length: items }, (_, index) =>
                h('li', { style: 'padding: 16px 14px' }, [
                  h(
                    'a',
                    { href: `#item-${index + 1}`, style: 'display: block; min-height: 44px' },
                    `Item ${index + 1}`,
                  ),
                ]),
              ),
            ),
          footer: () => [
            h('button', { type: 'button', class: 'btn btn-sm' }, 'Open'),
            h('button', { type: 'button', class: 'btn btn-sm' }, 'Quit'),
          ],
        }),
      ]),
  };
}

/** Room for everything: no fade. */
export const Fits: Story = {
  render: (args) => panel(args, 'auto', 3),
  play: async ({ canvasElement }) => {
    const wrap = canvasElement.querySelector('.popover-panel-body-wrap')!;
    await expect(wrap).not.toHaveClass('has-more');
  },
};

/** Too short: the content scrolls, the header and footer stay, and a fade says there is more. */
export const Scrolls: Story = {
  parameters: {
    // The hit-area check puts controls in a scrolled list in content coordinates and the footer in
    // window ones, so rows scrolled below the fold seem to overlap the footer. Fits checks the
    // same controls without scrolling.
    hitAreas: false,
  },
  render: (args) => panel(args, '320px', 12),
  play: async ({ canvasElement }) => {
    const body = canvasElement.querySelector<HTMLElement>('[data-panel-body]')!;
    const wrap = canvasElement.querySelector('.popover-panel-body-wrap')!;
    await expect(body.scrollHeight).toBeGreaterThan(body.clientHeight);
    await waitFor(() => expect(wrap).toHaveClass('has-more'), { timeout: LOAD_MARGIN_MS });
    body.scrollTop = body.scrollHeight;
    await waitFor(() => expect(wrap).not.toHaveClass('has-more'), { timeout: LOAD_MARGIN_MS });
    const footer = canvasElement.querySelector('footer')!;
    const frame = canvasElement.querySelector('section')!.getBoundingClientRect();
    await expect(footer.getBoundingClientRect().bottom).toBeLessThanOrEqual(frame.bottom + 0.5);
  },
};

/** No count. */
export const NoCount: Story = {
  args: { count: null, countLabel: null },
  render: (args) => panel(args, '240px', 1),
};
