import { HIGHLIGHT_MARGIN_MS, outside } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import type { Attention, AttentionRequest, SessionSummary } from '../../bindings';
import { liveSessions, STORY_HOME } from '../../test-utils/backend';
import { agoUs, folder, HOME, NOW_MS, summary } from './fixtures';
import { type Need, needOf } from './needs';
import NeedsCard from './NeedsCard.vue';

/** A card for one wait, its times moved to the real now so the wait reads the same every run. */
function need(
  request: AttentionRequest,
  overrides: Partial<SessionSummary> = {},
  wait: Partial<Attention> = {},
): Need {
  const attention: Attention = {
    request,
    since: agoUs(240),
    agent_id: null,
    mcp_server: null,
    ...wait,
  };
  const [session] = liveSessions(
    [
      summary('story', {
        ...folder(`${HOME}/work/alpha`),
        status: 'needs_you',
        status_since: attention.since,
        title: 'Hook helper',
        launcher: { kind: 'terminal', name: 'Terminal' },
        attention,
        attentions: [attention],
        ...overrides,
      }),
    ],
    NOW_MS,
  );
  return needOf(session!, session!.attentions[0]!, STORY_HOME);
}

const bash = (command: string): AttentionRequest => ({
  type: 'permission',
  tool_name: 'Bash',
  summary: command,
});

/** Nothing in the card spills past it, at the story's width. */
async function fitsTheCard(canvas: HTMLElement): Promise<void> {
  const card = canvas.querySelector('[data-test="need"]');
  if (!card) throw new Error('no card');
  const parts = [...card.querySelectorAll('p, h3, pre, button, a')];
  await expect(outside(card, parts)).toEqual([]);
  await expect(card.scrollWidth).toBeLessThanOrEqual(card.clientWidth);
}

/**
 * A Needs you card on Home (HOM-3, PRD 07 FR-3): a permission or a question, how long it has
 * waited, the project, launching app and session, the ask and its answers, and a link to the
 * conversation. Allow once and Deny answer a permission Nakama holds (RPL-2a); an end-of-turn
 * question's options send the picked one as a message (RPL-5); other questions are answered in
 * the session (FR-15).
 */
const meta = {
  title: 'Screens/Home/NeedsCard',
  component: NeedsCard,
  args: {
    need: need(bash('cargo add serde --features derive')),
    reply: { state: 'held', id: 'request-1' },
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '380px' } }, [h(NeedsCard, args)]),
  }),
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
  },
} satisfies Meta<typeof NeedsCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The card's answer buttons and its note. */
function decisions(canvas: HTMLElement) {
  const buttons = [...canvas.querySelectorAll<HTMLElement>('[data-test="need-action"]')];
  return {
    labels: buttons.map((button) => button.textContent.trim()),
    disabled: buttons.map((button) => button.getAttribute('aria-disabled') === 'true'),
    note: canvas.querySelector('[data-test="need-note"]')?.textContent.trim(),
  };
}

/**
 * Wants to run a command, held by Nakama (RPL-2a): Allow once and Deny, and the session asks
 * too. No remaining time is shown (Q82).
 */
export const Permission: Story = {
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Allow once', 'Deny'],
      disabled: [false, false],
      note: 'Also asking in the session',
    });
  },
};

/** Not held by Nakama (an older helper, or asked before Nakama started): answer in the session. */
export const PermissionInSession: Story = {
  args: { reply: { state: 'session' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: [],
      disabled: [],
      note: 'Answer in Terminal. Nakama is not holding this request.',
    });
  },
};

/** The answer is on its way: the buttons wait. */
export const PermissionSending: Story = {
  args: { reply: { state: 'sending', id: 'request-1', choice: 'allow' } },
  play: async ({ canvasElement }) => {
    await expect(decisions(canvasElement).disabled).toEqual([true, true]);
  },
};

/**
 * Answered from Nakama: what was decided, beside the buttons, which stay but do nothing so focus
 * on one is not lost. The note, a live region, says the choice too.
 */
export const PermissionDecided: Story = {
  args: { reply: { state: 'decided', choice: 'allow' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(canvasElement.querySelector('[data-test="need-decided"]')).toHaveTextContent(
      'Allowed',
    );
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Allow once', 'Deny'],
      disabled: [true, true],
      note: 'Allowed. Sent to the session.',
    });
    await expect(canvasElement.querySelector('[data-test="need-note"]')).toHaveAttribute(
      'role',
      'status',
    );
  },
};

/** The answer could not be sent: the buttons stay to try again. */
export const PermissionFailed: Story = {
  args: { reply: { state: 'failed', id: 'request-1', failure: 'failed' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Allow once', 'Deny'],
      disabled: [false, false],
      note: 'Could not send your answer. Try again, or answer in Terminal.',
    });
  },
};

/** Answered in the session before Nakama's answer arrived: the buttons stay, inert. */
export const PermissionAnsweredInSession: Story = {
  args: { reply: { state: 'failed', id: 'request-1', failure: 'not_pending' } },
  play: async ({ canvasElement }) => {
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Allow once', 'Deny'],
      disabled: [true, true],
      note: 'Already answered in the session.',
    });
  },
};

/** Reported by another agent: its tool tag sits beside the project (HOM-5). */
export const OtherTool: Story = {
  args: {
    need: need(bash('./gradlew assembleRelease'), {
      tool: { kind: 'other_agent', name: 'Cursor' },
    }),
  },
};

/** A long command wraps and, past eight lines, scrolls inside its block. */
export const LongCommand: Story = {
  args: {
    need: need(
      bash(
        Array.from(
          { length: 14 },
          (_, line) => `pnpm --filter @scope/package-${line} run build --mode production`,
        ).join(' && \\\n  '),
      ),
    ),
  },
};

/**
 * The command highlighted (CNV-7): keywords, strings and variables in the code colours, which meet
 * 4.5:1 on the code background in both themes. The text is the command as given.
 */
export const HighlightedCommand: Story = {
  args: { need: need(bash('if [ -f .env ]; then source .env; fi; echo "$DATABASE_URL" | wc -c')) },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    const code = canvasElement.querySelector<HTMLElement>('[data-test="need-summary"]')!;
    await waitFor(() => expect(code).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    const coloured = [...code.querySelectorAll<HTMLElement>('span[style]')].filter((span) =>
      span.style.color.includes('--shiki-'),
    );
    await expect(coloured.length).toBeGreaterThan(0);
    await expect(code.textContent).toBe(
      'if [ -f .env ]; then source .env; fi; echo "$DATABASE_URL" | wc -c',
    );
  },
};

/** A file path is not a command: it stays plain. */
export const PlainPath: Story = {
  args: { need: need({ type: 'permission', tool_name: 'Write', summary: 'docs/notes.md' }) },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    const code = canvasElement.querySelector<HTMLElement>('[data-test="need-summary"]')!;
    await expect(code).not.toHaveAttribute('data-highlighted');
    await expect(code.querySelector('span')).toBeNull();
  },
};

/** No summary of the call: the agent's own message instead. */
export const PermissionMessage: Story = {
  args: {
    need: need({
      type: 'permission',
      tool_name: null,
      message: 'Claude needs your permission to use a tool',
    }),
  },
};

/**
 * A message from another session held for approval in the session (Q86): it says so, has no
 * Allow or Deny, since only the session can approve it, and links to the conversation.
 */
export const HeldMessage: Story = {
  args: {
    need: need({
      type: 'held_message',
      message: 'A message from another session needs your approval',
    }),
  },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(canvasElement.querySelector('[data-test="need-ask"]')).toHaveTextContent(
      'A message from another session needs your approval in the session',
    );
    await expect(canvasElement.querySelector('[data-test="attention-kind"]')).toHaveTextContent(
      'Held message',
    );
    await expect(canvasElement.querySelectorAll('button')).toHaveLength(0);
    await expect(canvasElement.querySelector('[data-test="need-open"]')).not.toBeNull();
  },
};

/** A question with the agent's options as buttons; an option's description shows on hover. */
export const Question: Story = {
  args: {
    need: need(
      {
        type: 'question',
        origin: 'ask_user_question',
        question: 'Which name should the new module have?',
        options: [
          { label: 'stream', description: 'Matches the crate it wraps' },
          { label: 'events' },
          { label: 'feed' },
          { label: 'timeline' },
        ],
        multi_select: false,
      },
      { title: 'Stream review', launcher: { kind: 'claude_desktop', name: 'Claude Desktop' } },
    ),
  },
};

/**
 * Claude Desktop ends its turn with choices, and its session runs (RPL-5): each option sends its
 * label to the session as a message.
 */
export const EndOfTurnQuestion: Story = {
  args: {
    need: need(
      {
        type: 'question',
        origin: 'end_of_turn',
        question: 'Commit these changes?',
        options: [{ label: 'Commit' }, { label: 'Not yet' }],
        multi_select: false,
      },
      {
        launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
        process: { pid: 4242, liveness: 'running' },
      },
    ),
    answer: { state: 'options', held: null },
  },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Commit', 'Not yet'],
      disabled: [false, false],
      note: 'Sends your choice to the session as a message.',
    });
  },
};

/** The option is on its way: the buttons wait. */
export const EndOfTurnSending: Story = {
  args: { ...EndOfTurnQuestion.args, answer: { state: 'sending', option: 'Commit' } },
  play: async ({ canvasElement }) => {
    await expect(decisions(canvasElement).disabled).toEqual([true, true]);
  },
};

/** Sent: what was sent, in place of the buttons, until the session moves on. */
export const EndOfTurnSent: Story = {
  args: { ...EndOfTurnQuestion.args, answer: { state: 'sent', option: 'Commit' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(canvasElement.querySelector('[data-test="need-decided"]')).toHaveTextContent(
      'Sent “Commit”',
    );
    // The options stay, inert, so focus on one is not lost; the live note says what was sent.
    await expect(decisions(canvasElement)).toEqual({
      labels: ['Commit', 'Not yet'],
      disabled: [true, true],
      note: 'Sent “Commit”. Sent to the session.',
    });
  },
};

/** Claude Code's own question (FR-15): its options show, to answer in the session. */
export const AskUserQuestionInSession: Story = {
  args: Question.args,
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: ['stream', 'events', 'feed', 'timeline'],
      disabled: [true, true, true, true],
      note: 'Answer in the session',
    });
    await expect(canvasElement.querySelector('[data-test="need-open"]')).not.toBeNull();
  },
};

/**
 * Claude Code's own question, its call held by Nakama (Q84, draft until RPL-P4): a pick answers
 * the call, and the session asks too.
 */
export const AskUserQuestionHeld: Story = {
  args: { ...Question.args, answer: { state: 'options', held: 'attention-q' } },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement)).toEqual({
      labels: ['stream', 'events', 'feed', 'timeline'],
      disabled: [false, false, false, false],
      note: 'Also asking in the session',
    });
    // "Other", as the session's own picker offers, closed until asked for.
    const other = canvasElement.querySelector<HTMLElement>('[data-test="need-other"]');
    await expect(other?.textContent.trim()).toBe('Other');
    await expect(other?.getAttribute('aria-expanded')).toBe('false');
    await expect(canvasElement.querySelector('[data-test="need-words"]')).toBeNull();
  },
};

/**
 * "Other" on the held question (Q84, the user's decision): a field for the user's own words,
 * sent as typed, under the options.
 */
export const AskUserQuestionOther: Story = {
  args: AskUserQuestionHeld.args,
  play: async ({ canvasElement }) => {
    const other = canvasElement.querySelector<HTMLElement>('[data-test="need-other"]')!;
    await userEvent.click(other);
    const field = canvasElement.querySelector<HTMLTextAreaElement>(
      '[data-test="need-words-field"]',
    )!;
    await waitFor(() => expect(document.activeElement).toBe(field));
    await expect(other.getAttribute('aria-expanded')).toBe('true');
    const send = canvasElement.querySelector<HTMLElement>('[data-test="need-words-send"]')!;
    await expect(send.getAttribute('aria-disabled')).toBe('true');
    await userEvent.type(field, 'Call it pipeline, to match the docs');
    await expect(send.getAttribute('aria-disabled')).toBeNull();
    await fitsTheCard(canvasElement);
    await expect(outside(field.closest('[data-test="need"]')!, [field])).toEqual([]);
  },
};

/** The user's own words were sent: "Other" and the options stay, inert, with a long answer cut. */
export const AskUserQuestionOtherSent: Story = {
  args: {
    ...Question.args,
    answer: {
      state: 'sent',
      option:
        'Call it pipeline, to match the docs and the crate it wraps, and rename the old module to match',
    },
  },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    await expect(decisions(canvasElement).disabled).toEqual([true, true, true, true]);
    const other = canvasElement.querySelector<HTMLElement>('[data-test="need-other"]')!;
    await expect(other.getAttribute('aria-disabled')).toBe('true');
    await expect(
      canvasElement.querySelector('[data-test="need-decided"]')?.textContent.trim(),
    ).toBe(
      'Sent “Call it pipeline, to match the docs and the crate it wraps, and rename the old …”',
    );
  },
};

/** A question that ends the turn, with no options: answered in words, so no buttons. */
export const QuestionWithoutOptions: Story = {
  args: {
    need: need(
      {
        type: 'question',
        origin: 'end_of_turn',
        question: 'Should I also update the migration guide?\nIt still names the old flag.',
      },
      { launcher: null },
    ),
  },
};

/** An MCP server's form that takes several options. */
export const McpForm: Story = {
  args: {
    need: need(
      {
        type: 'question',
        origin: 'mcp_elicitation',
        question: 'Which boards should the tracker watch?',
        options: [{ label: 'Bugs' }, { label: 'Ideas' }, { label: 'Roadmap' }],
        multi_select: true,
      },
      {},
      { mcp_server: 'tracker' },
    ),
  },
};

/** A sub-agent waits, tagged as such; the title is too long and is cut off. */
export const SubAgentLongTitle: Story = {
  args: {
    need: need(
      bash('cargo test -p nakama-core'),
      {
        title:
          'Investigate why the retention pass occasionally blocks ingest on slow disks under load',
      },
      { agent_id: 'agent-1' },
    ),
  },
};

/** Answered while the pointer or focus kept it in place: no longer amber, and it says so. */
export const Answered: Story = {
  args: { answered: true },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    // The wait is over: "Answered" in place of a running time.
    await expect(canvasElement.querySelector('[data-test="need-time"]')).toBeNull();
    await expect(canvasElement.querySelector('[data-test="need-answered"]')).toHaveTextContent(
      'Answered',
    );
  },
};

/** Short options ("No", "OK"): each button is still at least 44 px wide (Q31). */
export const ShortOptions: Story = {
  args: {
    need: need({
      type: 'question',
      origin: 'ask_user_question',
      question: 'Go on?',
      options: [{ label: 'No' }, { label: 'OK' }, { label: '1' }],
      multi_select: false,
    }),
  },
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
    const widths = [...canvasElement.querySelectorAll('[data-test="need-action"]')].map(
      (button) => button.getBoundingClientRect().width,
    );
    await expect(widths).toHaveLength(3);
    for (const width of widths) {
      // oxlint-disable-next-line no-await-in-loop -- one assertion per button
      await expect(width).toBeGreaterThanOrEqual(44);
    }
  },
};

/** A narrow window: the footer wraps under the note, nothing scrolls sideways. */
export const Narrow: Story = {
  args: Question.args,
  render: (args) => ({
    setup: () => () => h('div', { style: { width: '280px' } }, [h(NeedsCard, args)]),
  }),
};
