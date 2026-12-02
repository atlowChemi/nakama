import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, waitFor } from 'storybook/test';
import { h, nextTick, ref, useTemplateRef } from 'vue';

import CodeLine from '../blocks/CodeLine.vue';
import { useRovingFocus } from '../focus/useRovingFocus';
import { LOAD_MARGIN_MS } from '../test-utils/layout';
import AttentionRow from './AttentionRow.vue';
import CollapseList from './CollapseList.vue';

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

const TITLES = [
  'Add rate limiting to /login',
  'Checkout page redesign',
  'Bump Terraform providers',
];

/** Three rows in a CollapseList with roving focus, as the menu bar popover lists them. */
function collapsing() {
  const titles = ref([...TITLES]);
  return {
    titles,
    render: () => ({
      setup: () => {
        const list = useTemplateRef<HTMLElement>('list');
        const roving = useRovingFocus(list, { rows: '[data-row]' });
        return () =>
          h(
            'div',
            {
              ref: 'list',
              style: 'width: 380px',
              onKeydown: roving.onKeydown,
              onFocusin: roving.onFocusin,
              onFocusout: roving.onFocusout,
            },
            [
              h(CollapseList, { label: 'Sessions that need you' }, () =>
                titles.value.map((title) =>
                  h('li', { key: title }, [
                    h(
                      AttentionRow,
                      { kind: 'Permission', title, href: '#', 'data-row': '' },
                      { default: () => h('p', 'Wants to run Bash') },
                    ),
                  ]),
                ),
              ),
            ],
          );
      },
    }),
  };
}

function rowTitles(canvas: HTMLElement): string[] {
  return [...canvas.querySelectorAll('[data-row] h3')].map((title) => title.textContent.trim());
}

const motion = collapsing();

/**
 * A row answered elsewhere collapses out in 120 ms (`--duration-fast`), and focus moves from it to
 * the row that takes its place.
 */
export const Collapse: Story = {
  render: motion.render,
  beforeEach: () => {
    motion.titles.value = [...TITLES];
  },
  play: async ({ canvasElement }) => {
    const rows = [...canvasElement.querySelectorAll<HTMLElement>('[data-row]')];
    rows[1]!.focus();
    motion.titles.value = [TITLES[0]!, TITLES[2]!];
    await nextTick();
    const leaving = rows[1]!.closest('li')!;
    if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      await expect(leaving).toHaveClass('collapse-list-leave-active');
      await expect(getComputedStyle(leaving).transitionDuration).toBe('0.12s, 0.12s');
    }
    await waitFor(() => expect(leaving.isConnected).toBe(false), { timeout: LOAD_MARGIN_MS });
    await expect(rowTitles(canvasElement)).toEqual([TITLES[0], TITLES[2]]);
    await waitFor(() => expect(canvasElement.querySelectorAll('[data-row]')[1]).toHaveFocus());
  },
};

/** With reduced motion the row goes at once: the stylesheet turns the transition off. */
export const CollapseReducedMotion: Story = {
  render: motion.render,
  beforeEach: () => {
    motion.titles.value = [...TITLES];
  },
  play: async ({ canvasElement }) => {
    const reduced: CSSStyleRule[] = [];
    for (const sheet of document.styleSheets) {
      for (const media of sheet.cssRules) {
        if (!(media instanceof CSSMediaRule)) continue;
        if (!media.conditionText.includes('prefers-reduced-motion')) continue;
        for (const rule of media.cssRules) {
          if (rule instanceof CSSStyleRule && rule.selectorText === '.collapse-list-leave-active') {
            reduced.push(rule);
          }
        }
      }
    }
    await expect(reduced.map((rule) => rule.style.transitionProperty)).toEqual(['none']);
    motion.titles.value = [TITLES[0]!];
    await waitFor(() => expect(rowTitles(canvasElement)).toEqual([TITLES[0]]), {
      timeout: LOAD_MARGIN_MS,
    });
  },
};
