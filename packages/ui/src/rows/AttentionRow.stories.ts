import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import CodeLine from '../blocks/CodeLine.vue';
import AttentionRow from './AttentionRow.vue';

/** One thing an agent waits on you for, as a row of a narrow list (the menu bar popover). */
const meta = {
  title: 'Components/Rows/AttentionRow',
  component: AttentionRow,
  args: {
    kind: 'Permission',
    title: 'Add rate limiting to /login',
    href: '#/agents/example/1',
    openHint: 'Add rate limiting to /login in Nakama',
    level: 3,
  },
} satisfies Meta<typeof AttentionRow>;

export default meta;
type Story = StoryObj<typeof meta>;
/** What a story's render function gets: the component's props. */
type Args = Parameters<NonNullable<Story['render']>>[0];

function row(args: Args, body: () => unknown[], actions: () => unknown[]) {
  return {
    setup: () => () =>
      h('div', { style: 'width: 380px' }, [
        h(AttentionRow, args, {
          time: () => '12m',
          meta: () => [h('span', 'acme-api'), h('span', '· Terminal')],
          default: body,
          actions,
        }),
      ]),
  };
}

/** A permission: what it wants to run, in code, and its buttons. */
export const Permission: Story = {
  render: (args) =>
    row(
      args,
      () => [
        h('p', { style: 'font-size: 12px' }, 'Wants to run Bash'),
        h(CodeLine, { code: 'npm run migrate -- --env staging' }),
      ],
      () => [
        h('button', { type: 'button', class: 'btn btn-sm btn-primary' }, 'Allow once'),
        h('button', { type: 'button', class: 'btn btn-sm' }, 'Deny'),
      ],
    ),
};

/** A title too long for one line is cut off; its tooltip holds the rest. */
export const LongTitle: Story = {
  args: {
    kind: 'Question',
    title: 'Rewrite the getting-started guide for the new CLI flags and the renamed config files',
  },
  render: (args) =>
    row(
      args,
      () => [h('p', 'Should the new guide keep a short migration section?')],
      () => [h('button', { type: 'button', class: 'btn btn-sm' }, '4 options · Choose in Nakama')],
    ),
  play: async ({ canvasElement }) => {
    const text = canvasElement.querySelector<HTMLElement>('.attention-row-title-text')!;
    // One line, cut off inside the row.
    await expect(text.scrollWidth).toBeGreaterThan(text.clientWidth);
    const article = canvasElement.querySelector('article')!;
    await expect(article.getBoundingClientRect().width).toBeLessThanOrEqual(380);
  },
};
