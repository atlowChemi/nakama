import { outside } from '@nakama/ui/test-utils/layout';
import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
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
 * conversation. The answers are shown but cannot be used until replies land (PRD 09).
 */
const meta = {
  title: 'Screens/Home/NeedsCard',
  component: NeedsCard,
  args: { need: need(bash('cargo add serde --features derive')) },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '380px' } }, [h(NeedsCard, args)]),
  }),
  play: async ({ canvasElement }) => {
    await fitsTheCard(canvasElement);
  },
} satisfies Meta<typeof NeedsCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Wants to run a command: Allow once and Deny. */
export const Permission: Story = {};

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
