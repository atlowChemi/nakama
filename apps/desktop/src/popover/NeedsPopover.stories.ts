import { HIGHLIGHT_MARGIN_MS, LOAD_MARGIN_MS } from '@nakama/ui/test-utils/layout';
import { SHOW_DELAY_MS } from '@nakama/ui/tooltip/useTooltip';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h, ref } from 'vue';

import type { SessionSummary } from '../bindings';
import type { PermissionReply } from '../replies/permissions';
import type { QuestionReply } from '../replies/questions';
import { summary } from '../screens/home/fixtures';
import { liveSessions } from '../test-utils/backend';
import {
  boardSessions,
  endOfTurn,
  heldMessage,
  manySessions,
  NOW_MS,
  permission,
  question,
  RUNNING,
  wait,
  waiting,
} from './fixtures';
import NeedsPopover from './NeedsPopover.vue';
import { type PopoverRow, popoverRows, quietLine } from './rows';
import { naturalHeight } from './useContentHeight';

/** The popover's window: 380 points wide, and as tall as the board's tallest (640). */
const WIDTH = 380;
const MAX_HEIGHT = 640;

function props(sessions: SessionSummary[], connection: 'connected' | 'none' = 'connected') {
  const live = liveSessions(sessions, NOW_MS);
  return {
    rows: popoverRows(live),
    count: live.filter((session) => session.status === 'needs_you').length,
    quiet: quietLine(live),
    connection,
  };
}

/** The popover in a window of `height` (the backend sizes it to the content, up to its limit). */
function inWindow(sessions: SessionSummary[], height: string, connection?: 'connected' | 'none') {
  return {
    setup: () => {
      const view = ref<InstanceType<typeof NeedsPopover> | null>(null);
      return () =>
        h('div', { style: `width: ${WIDTH}px; height: ${height}`, 'data-test': 'window' }, [
          h(NeedsPopover, { ref: view, ...props(sessions, connection) }),
        ]);
    },
  };
}

function rows(canvas: HTMLElement): HTMLElement[] {
  return [...canvas.querySelectorAll<HTMLElement>('[data-test="popover-row"]')];
}

function openTooltip(): Element | null {
  return document.querySelector('[data-test="tooltip"][data-open]');
}

/**
 * The menu bar popover (SHL-D1): what needs you, oldest first. Its window is as tall as its rows,
 * up to 640 points; the stories show it at its natural height or at the limit.
 */
const meta = {
  title: 'Popover/NeedsPopover',
  component: NeedsPopover,
  // Each story renders its own window around it (inWindow); these are the board's first sessions.
  args: props(boardSessions()),
} satisfies Meta<typeof NeedsPopover>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * Nothing held by Nakama (the board's A): each permission says to answer in its session; Claude
 * Code's own question shows its options aria-disabled (FR-15), one note says why and each
 * button's tooltip names the session's own app.
 */
export const RepliesNotEnabled: Story = {
  render: () => inWindow(boardSessions(), 'auto'),
  play: async ({ canvasElement }) => {
    const note = canvasElement.querySelector('[data-test="popover-note"]')!;
    await expect(note).toHaveTextContent('Some questions can only be answered in their session.');
    await expect(canvasElement.querySelectorAll('[data-test="popover-row-decision"]')).toHaveLength(
      0,
    );
    const notes = [
      ...canvasElement.querySelectorAll<HTMLElement>('[data-test="popover-row-reply-note"]'),
    ];
    await expect(notes.map((line) => line.textContent.trim())).toEqual([
      'Answer in Terminal. Nakama is not holding this request.',
      'Answer in VS Code. Nakama is not holding this request.',
    ]);
    const buttons = [
      ...canvasElement.querySelectorAll<HTMLElement>('[data-test="popover-row-answer"]'),
    ];
    await expect(buttons.map((button) => button.textContent.trim())).toEqual([
      'Keep behind a flag',
      'Remove it',
    ]);
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual(
      buttons.map(() => 'true'),
    );
    await expect(
      buttons.filter((button) => !button.getAttribute('aria-describedby')?.includes(note.id)),
    ).toEqual([]);
    // Focusable, so its tooltip opens from the keyboard too.
    buttons[0]!.focus();
    await waitFor(
      () => {
        const tip = openTooltip();
        if (!tip) throw new Error('no tooltip');
        return expect(tip).toHaveTextContent('Answer in the session, in Claude Desktop.');
      },
      { timeout: SHOW_DELAY_MS + LOAD_MARGIN_MS },
    );
    buttons[0]!.blur();
    // Closed again, so it covers no row's title when the hit areas are checked.
    await waitFor(() => expect(openTooltip()).toBeNull());
  },
};

/**
 * Claude Desktop ends its turn with choices in a running session (RPL-5): the options send the
 * picked one as a message, and no note at the top is needed.
 */
export const EndOfTurnQuestion: Story = {
  render: () => ({
    setup: () => () =>
      h('div', { style: `width: ${WIDTH}px; height: auto`, 'data-test': 'window' }, [
        h(NeedsPopover, {
          ...props([
            waiting(
              'wrap',
              'web-app',
              [wait(endOfTurn('Commit these changes?', ['Commit', 'Not yet']), 60)],
              {
                ...RUNNING,
                title: 'Checkout page redesign',
                launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
              },
            ),
          ]),
          answerOf: (): QuestionReply => ({ state: 'options', held: null }),
        }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('[data-test="popover-note"]')).toBeNull();
    const buttons = [
      ...canvasElement.querySelectorAll<HTMLElement>('[data-test="popover-row-answer"]'),
    ];
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual([
      null,
      null,
    ]);
    await expect(
      canvasElement.querySelector('[data-test="popover-row-answer-note"]'),
    ).toHaveTextContent('Sends your choice to the session as a message.');
  },
};

/** The popover with `reply` for every permission row, as Nakama would answer it (RPL-2c). */
function withReplies(reply: (row: PopoverRow) => PermissionReply) {
  return {
    setup: () => () =>
      h('div', { style: `width: ${WIDTH}px; height: auto`, 'data-test': 'window' }, [
        h(NeedsPopover, { ...props(boardSessions()), replyOf: reply }),
      ]),
  };
}

/**
 * Nakama holds both permissions (RPL-2c): Allow once and Deny answer them from here, and the
 * line beside them says the session asks too. No remaining time is shown (Q82).
 */
export const PermissionHeld: Story = {
  render: () => withReplies((row) => ({ state: 'held', id: row.id })),
  play: async ({ canvasElement }) => {
    const buttons = [
      ...canvasElement.querySelectorAll<HTMLElement>('[data-test="popover-row-decision"]'),
    ];
    await expect(buttons.map((button) => button.textContent.trim())).toEqual([
      'Allow once',
      'Deny',
      'Allow once',
      'Deny',
    ]);
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual(
      buttons.map(() => null),
    );
    await expect(
      [...canvasElement.querySelectorAll('[data-test="popover-row-reply-note"]')].map((line) =>
        line.textContent.trim(),
      ),
    ).toEqual(['Also asking in the session', 'Also asking in the session']);
    await expect(canvasElement.textContent).not.toMatch(/left|remaining/i);
  },
};

/** One answer on its way, and one sent (RPL-2c). */
export const PermissionStates: Story = {
  render: () =>
    withReplies((row) =>
      row.key.id === 'login'
        ? { state: 'sending', id: row.id, choice: 'allow' }
        : { state: 'decided', choice: 'deny' },
    ),
  play: async ({ canvasElement }) => {
    const [sending, , decided] = rows(canvasElement);
    const buttons = [
      ...sending!.querySelectorAll<HTMLElement>('[data-test="popover-row-decision"]'),
    ];
    await expect(buttons.map((button) => button.getAttribute('aria-disabled'))).toEqual([
      'true',
      'true',
    ]);
    await expect(decided!.querySelector('[data-test="popover-row-decided"]')).toHaveTextContent(
      'Denied',
    );
    await expect(decided!.querySelector('[data-test="popover-row-reply-note"]')).toHaveTextContent(
      'Denied. Sent to the session.',
    );
    // The buttons stay, inert, so focus on one is not lost.
    await expect(
      [...decided!.querySelectorAll('button[data-test="popover-row-decision"]')].map((button) =>
        button.getAttribute('aria-disabled'),
      ),
    ).toEqual(['true', 'true']);
  },
};

/** Sending failed: the buttons stay to try again, and the line says what to do. */
export const PermissionFailed: Story = {
  render: () => withReplies((row) => ({ state: 'failed', id: row.id, failure: 'failed' })),
  play: async ({ canvasElement }) => {
    const [first] = rows(canvasElement);
    await expect(first!.querySelectorAll('[data-test="popover-row-decision"]')).toHaveLength(2);
    await expect(first!.querySelector('[data-test="popover-row-reply-note"]')).toHaveTextContent(
      'Could not send your answer. Try again, or answer in Terminal.',
    );
  },
};

/**
 * Keyboard (SHL-D1): focus starts on the first row; Up and Down move between rows, one tab stop
 * for the list; Tab walks the focused row's buttons and then leaves for the footer.
 */
export const Keyboard: Story = {
  render: () => inWindow(boardSessions(), 'auto'),
  play: async ({ canvasElement }) => {
    const all = rows(canvasElement);
    const start = canvasElement.querySelector<HTMLElement>('[data-test="popover-open-app"]')!;
    // As the backend's popover_shown does.
    all[0]!.closest('ul')!.querySelector<HTMLElement>('[data-row]')!.focus();
    await expect(all[0]).toHaveFocus();
    await userEvent.keyboard('{ArrowDown}');
    await expect(all[1]).toHaveFocus();
    await userEvent.keyboard('{ArrowDown}{ArrowDown}');
    await expect(all[2]).toHaveFocus();
    await userEvent.keyboard('{ArrowUp}');
    await expect(all[1]).toHaveFocus();
    // Into the row: its title, its two options, Open; then out of the list.
    const visited: string[] = [];
    const inRow: boolean[] = [];
    await userEvent.tab();
    for (const _ of [1, 2, 3, 4]) {
      visited.push(document.activeElement?.textContent.trim().slice(0, 18) ?? '');
      inRow.push(all[1]!.contains(document.activeElement));
      // oxlint-disable-next-line no-await-in-loop -- each Tab moves focus from the last one
      await userEvent.tab();
    }
    await expect(inRow).toEqual([true, true, true, true]);
    await expect(visited).toEqual([
      'Checkout page rede',
      'Keep behind a flag',
      'Remove it',
      'Open Checkout page',
    ]);
    await expect(start).toHaveFocus();
    // Back: Shift-Tab returns to the row's last control, not another row's.
    await userEvent.tab({ shift: true });
    await expect(all[1]!.contains(document.activeElement)).toBe(true);
    // Focus rings are visible.
    await userEvent.keyboard('{ArrowUp}');
    await expect(getComputedStyle(all[0]!).outlineStyle).toBe('solid');
    // Leave nothing open over the rows for the checks after the story.
    all[0]!.blur();
    await waitFor(() => expect(openTooltip()).toBeNull(), { timeout: LOAD_MARGIN_MS });
  },
};

/**
 * Many asks, long text (the board's B): the window stops at 640 and the list scrolls under a fade,
 * keeping the header and footer. Long titles and commands stay on one line, questions on two.
 */
export const ManyAndLong: Story = {
  parameters: {
    // The hit-area check puts controls in a scrolled list in content coordinates and the footer in
    // window ones, so rows scrolled below the fold seem to overlap the footer. LongText checks the
    // same rows without scrolling.
    hitAreas: false,
  },
  render: () => inWindow(manySessions(), `${MAX_HEIGHT}px`),
  play: async ({ canvasElement }) => {
    const body = canvasElement.querySelector<HTMLElement>('[data-panel-body]')!;
    await expect(body.scrollHeight).toBeGreaterThan(body.clientHeight);
    await waitFor(
      () => expect(canvasElement.querySelector('.popover-panel-body-wrap')).toHaveClass('has-more'),
      { timeout: LOAD_MARGIN_MS },
    );
    const panel = canvasElement.querySelector<HTMLElement>('[data-test="popover-panel"]')!;
    const frame = canvasElement.querySelector<HTMLElement>('[data-test="window"]')!;
    await expect(panel.getBoundingClientRect().height).toBeLessThanOrEqual(
      frame.getBoundingClientRect().height + 0.5,
    );
    const [first, second] = rows(canvasElement);
    // The title: one line, cut off.
    const title = first!.querySelector<HTMLElement>('.attention-row-title-text')!;
    await expect(title.scrollWidth).toBeGreaterThan(title.clientWidth);
    // The question: two lines at most.
    const asked = first!.querySelector<HTMLElement>('[data-test="popover-row-question"]')!;
    const line = Number.parseFloat(getComputedStyle(asked).lineHeight);
    await expect(asked.clientHeight).toBeLessThanOrEqual(line * 2 + 1);
    await expect(asked.scrollHeight).toBeGreaterThan(asked.clientHeight);
    // More than three options: one button to Nakama.
    await expect(first!.querySelector('[data-test="popover-row-choose"]')).toHaveTextContent(
      '4 options · Choose in Nakama',
    );
    // A tool label, and the long command cut on one line.
    await expect(second!.querySelector('[data-test="tool-tag-text"]')).toHaveTextContent('Cursor');
    const code = second!.querySelector<HTMLElement>('[data-test="popover-row-summary"]')!;
    await expect(code.scrollWidth).toBeGreaterThan(code.clientWidth);
    // Nothing spills past the window's width.
    const right = frame.getBoundingClientRect().right + 0.5;
    await expect(
      rows(canvasElement).filter((row) => row.getBoundingClientRect().right > right),
    ).toEqual([]);
  },
};

/** The long rows at their natural height, for the hit-area and layout checks without scrolling. */
export const LongText: Story = {
  render: () => inWindow(manySessions(0), 'auto'),
};

/** Waits for the open tooltip to say `text`. */
async function expectTooltip(text: string): Promise<void> {
  await waitFor(
    () => {
      const tip = openTooltip();
      if (!tip) throw new Error('no tooltip');
      return expect(tip).toHaveTextContent(text);
    },
    { timeout: SHOW_DELAY_MS + LOAD_MARGIN_MS },
  );
}

const LONG_MESSAGE =
  'Claude needs your permission to use a tool it has not used in this project before. It will read the files under the config folder and write a new settings file next to them.';

/**
 * Text cut to two lines (a question, or a permission's own words when it has no summary) shows in
 * full in a tooltip on hover.
 */
export const ClampedText: Story = {
  render: () =>
    inWindow(
      [
        waiting(
          'm',
          'acme-api',
          [
            wait(
              { type: 'permission', tool_name: 'Write', summary: null, message: LONG_MESSAGE },
              120,
            ),
          ],
          { title: 'Write the settings' },
        ),
        waiting('q', 'web-app', [wait(question(LONG_MESSAGE, ['Yes', 'No']), 60)], {
          title: 'Ask about the settings',
        }),
      ],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    for (const test of ['popover-row-message', 'popover-row-question']) {
      const text = canvasElement.querySelector<HTMLElement>(`[data-test="${test}"]`)!;
      // oxlint-disable-next-line no-await-in-loop -- one tooltip after the other
      await expect(text.scrollHeight).toBeGreaterThan(text.clientHeight);
      // oxlint-disable-next-line no-await-in-loop -- one tooltip after the other
      await userEvent.hover(text);
      // oxlint-disable-next-line no-await-in-loop -- one tooltip after the other
      await expectTooltip(LONG_MESSAGE);
      // oxlint-disable-next-line no-await-in-loop -- one tooltip after the other
      await userEvent.unhover(text);
      // oxlint-disable-next-line no-await-in-loop -- one tooltip after the other
      await waitFor(() => expect(openTooltip()).toBeNull(), { timeout: LOAD_MARGIN_MS });
    }
  },
};

/** Three short options fit on one line beside Open: they show as buttons. */
export const OptionsThatFit: Story = {
  render: () =>
    inWindow(
      [waiting('q', 'acme-api', [wait(question('Ship it?', ['Yes', 'No', 'Later']), 60)])],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    await expect(
      [...canvasElement.querySelectorAll('[data-test="popover-row-answer"]')].map((button) =>
        button.textContent.trim(),
      ),
    ).toEqual(['Yes', 'No', 'Later']);
    await expect(canvasElement.querySelector('[data-test="popover-row-choose"]')).toBeNull();
  },
};

/** Three options too long for one line: one "Choose in Nakama" in their place. */
export const OptionsThatDoNotFit: Story = {
  render: () =>
    inWindow(
      [
        waiting('q', 'acme-api', [
          wait(
            question('Where should the cache live?', [
              'In the shared Redis cluster',
              'In process memory',
              'On local disk',
            ]),
            60,
          ),
        ]),
      ],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    await waitFor(
      () =>
        expect(canvasElement.querySelector('[data-test="popover-row-choose"]')).toHaveTextContent(
          '3 options · Choose in Nakama',
        ),
      { timeout: LOAD_MARGIN_MS },
    );
    await expect(canvasElement.querySelector('[data-test="popover-row-answer"]')).toBeNull();
  },
};

/**
 * A message from another session held for approval in the session (Q86), beside a permission in
 * the same session: a row of its own, saying so, with no answers, only Open.
 */
export const HeldMessage: Story = {
  render: () =>
    inWindow(
      [
        waiting(
          'held',
          'alpha',
          [wait(permission('Bash', 'pnpm test'), 90), wait(heldMessage(), 30)],
          { title: 'Release notes', launcher: { kind: 'terminal', name: 'Terminal' } },
        ),
      ],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    const [first, held] = rows(canvasElement);
    await expect(first).toHaveAttribute('data-kind', 'permission');
    await expect(held).toHaveAttribute('data-kind', 'held_message');
    await expect(held!.querySelector('[data-test="attention-row-kind"]')).toHaveTextContent(
      'Held message',
    );
    await expect(held!.querySelector('[data-test="popover-row-ask"]')).toHaveTextContent(
      'A message from another session needs your approval in the session',
    );
    await expect(held!.querySelectorAll('button')).toHaveLength(0);
    await expect(held!.querySelector('[data-test="attention-row-open"]')).not.toBeNull();
  },
};

/**
 * A Bash command highlighted on its line (CNV-7), and a file path left plain: only commands are
 * code. Coloured once Shiki has loaded, in the code colours on the code background.
 */
export const HighlightedCommand: Story = {
  render: () =>
    inWindow(
      [
        waiting(
          'bash',
          'alpha',
          [wait(permission('Bash', 'rm -rf "target/debug" && cargo build'), 90)],
          {
            title: 'Clean build',
          },
        ),
        waiting('edit', 'beta', [wait(permission('Edit', 'src/main.rs'), 60)], {
          title: 'Fix the parser',
        }),
      ],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    const [command, path] = rows(canvasElement).map((row) =>
      row.querySelector<HTMLElement>('[data-test="popover-row-summary"]')!,
    );
    await waitFor(() => expect(command).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    const coloured = [...command!.querySelectorAll<HTMLElement>('span[style]')].filter((span) =>
      span.style.color.includes('--shiki-'),
    );
    await expect(coloured.length).toBeGreaterThan(0);
    await expect(command).toHaveTextContent('rm -rf "target/debug" && cargo build');
    await expect(path).not.toHaveAttribute('data-highlighted');
    await expect(path).toHaveTextContent('src/main.rs');
  },
};

/** Nothing needs you (the board's C): Q17's copy and what is working and idle. */
export const NothingNeedsYou: Story = {
  render: () =>
    inWindow(
      [
        summary('w1', { status: 'working' }),
        summary('w2', { status: 'working' }),
        summary('i1', { status: 'idle' }),
      ],
      'auto',
    ),
  play: async ({ canvasElement }) => {
    const empty = canvasElement.querySelector('[data-test="popover-empty"]')!;
    await expect(empty).toHaveTextContent('None of your nakama need you');
    await expect(empty).toHaveTextContent('2 working · 1 idle, across 1 project');
    await expect(canvasElement.querySelector('[data-test="popover-panel-count"]')).toBeNull();
  },
};

/** No agent connected (the board's D): it points to Connect. */
export const NotConnected: Story = {
  render: () => inWindow([], 'auto', 'none'),
  play: async ({ canvasElement }) => {
    await expect(
      canvasElement.querySelector('[data-test="popover-not-connected"]'),
    ).toHaveTextContent('Nakama is not connected yet');
    await expect(canvasElement.querySelector('[data-test="popover-connect"]')).toHaveTextContent(
      'Connect Claude Code',
    );
  },
};

/**
 * The height the window asks for: header, all the rows and footer, whatever the window's size is
 * now, so a window cut down to its limit still knows how tall the rows would be.
 */
export const NaturalHeight: Story = {
  render: () => inWindow(boardSessions(), 'auto'),
  play: async ({ canvasElement }) => {
    const frame = canvasElement.querySelector<HTMLElement>('[data-test="window"]')!;
    const natural = frame.getBoundingClientRect().height;
    await expect(Math.abs(naturalHeight(frame) - natural)).toBeLessThanOrEqual(1);
    // A window cut down to its limit, and one taller than the rows (after rows went away): both
    // still ask for the rows' own height.
    for (const height of ['240px', '900px']) {
      frame.style.height = height;
      // oxlint-disable-next-line no-await-in-loop -- one window size after the other
      await expect({ height, within1px: Math.abs(naturalHeight(frame) - natural) <= 1 }).toEqual({
        height,
        within1px: true,
      });
    }
    frame.style.height = 'auto';
  },
};
