/**
 * Made-up conversations for the conversation view's stories and tests: every item kind, in the
 * order an agent writes them, and hostile markdown (ADR 0003). Times are fixed instants.
 */
import type {
  ConversationChange,
  Image,
  ImageAt,
  ImageData,
  Item,
  ParseStats,
} from '../../bindings';

const AT = Date.UTC(2026, 11, 3, 10, 42);
const RESPONSE = { message_id: 'msg-1', model: 'claude-opus-5-5' };

/** No skipped or unknown lines. */
export const CLEAN_STATS: ParseStats = {
  lines: 0,
  skipped: {},
  unknown: {},
  malformed: 0,
  oversized: 0,
};

/** What an agent's reply says about a `<script>` it was shown: it must render as text (AC-4). */
export const HOSTILE_REPLY = [
  'The page had this in it:',
  '',
  '<script>window.hostile = true</script>',
  '<img src="x" onerror="window.hostile = true">',
  '',
  'and a [bad link](javascript:window.hostile=true).',
].join('\n');

/** A conversation with one item of every kind, in the order an agent writes them. */
export function conversationFixture(): Item[] {
  let minute = 0;
  const at = () => AT + 60_000 * minute++;
  return [
    {
      id: 'p1',
      at_ms: at(),
      kind: 'prompt',
      text: 'Run the tests, then fix the failing one in the parser.',
      author: { type: 'human' },
    },
    {
      id: 'th1',
      at_ms: at(),
      kind: 'thinking',
      text: 'The parser test fails on a CRLF line.',
      response: RESPONSE,
    },
    {
      id: 'tx1',
      at_ms: at(),
      kind: 'text',
      text: 'I will run the **tests** first:\n\n```ts\nconst answer = 42;\n```',
      response: RESPONSE,
    },
    {
      id: 't1',
      at_ms: at(),
      kind: 'tool_call',
      tool_use_id: 'toolu_1',
      name: 'Bash',
      input: { command: 'pnpm test', description: 'Run the tests' },
      response: RESPONSE,
      status: 'failed',
      output: 'FAIL parser.test.ts\n  ✕ reads CRLF lines',
      duration_ms: 4200,
    },
    {
      id: 't2',
      at_ms: at(),
      kind: 'tool_call',
      tool_use_id: 'toolu_2',
      name: 'Edit',
      input: { file_path: '/Users/dev/code/nakama/src/parser.ts' },
      response: RESPONSE,
      status: 'succeeded',
      output: 'Edited.',
      decision: { allowed: true, by: 'hook' },
      duration_ms: 310,
    },
    {
      id: 'q1',
      at_ms: at(),
      kind: 'question',
      tool_use_id: 'toolu_3',
      questions: [
        {
          question: 'Should I also fix the other line endings?',
          header: 'Scope',
          multi_select: false,
          options: ['Yes', 'No'],
        },
      ],
      outcome: {
        state: 'answered',
        answers: [{ question: 'Should I also fix the other line endings?', answer: 'Yes' }],
      },
      response: RESPONSE,
    },
    {
      id: 'pl1',
      at_ms: at(),
      kind: 'plan_update',
      tool_use_id: 'toolu_4',
      edit: { type: 'replace' },
      plan: {
        steps: [
          { content: 'Run the tests', status: 'completed' },
          { content: 'Fix the parser', status: 'in_progress' },
          { content: 'Run them again', status: 'pending' },
        ],
      },
      response: RESPONSE,
    },
    {
      id: 'pm1',
      at_ms: at(),
      kind: 'prompt',
      text: 'Also check the Windows fixtures.',
      author: { type: 'inbox', sent_from_nakama: true },
    },
    {
      id: 'peer1',
      at_ms: at(),
      kind: 'peer_message',
      text: 'The reviewer found the same bug in the tail reader.',
      sender: 'reviewer',
    },
    {
      id: 'task1',
      at_ms: at(),
      kind: 'task_result',
      task_id: 'task-1',
      task: 'subagent',
      label: 'Check the Windows fixtures',
      status: 'completed',
      result: 'All **12** fixtures read.',
    },
    { id: 'i1', at_ms: at(), kind: 'interrupt' },
    {
      id: 'c1',
      at_ms: at(),
      kind: 'compaction',
      pre_tokens: 120_000,
      post_tokens: 18_000,
      summary: 'The user asked to fix the parser; the tests now pass.',
    },
    {
      id: 's1',
      at_ms: at(),
      kind: 'slash_command',
      name: 'model',
      args: 'opus',
      output: 'Set model to Opus',
    },
    {
      id: 'sh1',
      at_ms: at(),
      kind: 'shell_command',
      command: 'git status',
      output: 'nothing to commit',
    },
    { id: 'n1', at_ms: at(), kind: 'notice', text: 'Auto-compact is on.' },
    { id: 'tx2', at_ms: at(), kind: 'text', text: HOSTILE_REPLY, response: RESPONSE },
    {
      id: 'r1',
      at_ms: at(),
      kind: 'recap',
      tool_use_id: 'toolu_5',
      recap: 'The parser reads CRLF lines now, and the tests pass.',
      ask: 'Commit the fix?',
      response: RESPONSE,
    },
  ];
}

/** `count` short exchanges: a prompt, a reply and a tool call each. */
export function longConversation(count: number): Item[] {
  const items: Item[] = [];
  for (let index = 0; index < count; index += 1) {
    items.push(
      { id: `p${index}`, kind: 'prompt', text: `Prompt ${index}`, author: { type: 'human' } },
      { id: `r${index}`, kind: 'text', text: `Reply **${index}**`, response: RESPONSE },
      {
        id: `t${index}`,
        kind: 'tool_call',
        tool_use_id: `toolu_${index}`,
        name: 'Read',
        input: { file_path: `/Users/dev/code/file-${index}.ts` },
        response: RESPONSE,
        status: 'succeeded',
        output: 'ok',
        duration_ms: 12,
      },
    );
  }
  return items;
}

/** The changes the backend sends when a conversation with `items` opens and is read. */
export function openedWith(items: readonly Item[]): ConversationChange[] {
  return [
    { event: 'reset' },
    { event: 'items', appended: [...items], updated: [], usage: [], stats: CLEAN_STATS },
    { event: 'meta', meta: { title: null, queued: [] } },
    { event: 'loaded', stats: CLEAN_STATS },
  ];
}

/** A made-up 160 × 100 PNG: a window with a title bar and a few grey rows. */
export const PICTURE_PNG =
  'iVBORw0KGgoAAAANSUhEUgAAAKAAAABkCAIAAACO1KzYAAAA60lEQVR42u3ZwQmAMBBFwfRlT3bl3bMFWE0OHlJAihCWzWbgVZABYb/tOC8VrnkCwAIswAIswAIswIAFWIAFWID1C7h/Q4UDDFiABViABViABRiw9gK+n1cJAwwYMGDAgAVYmYHlDhZgARZgARZgwPI3SbGTBWDAgAEDBizAWgtY7mABFmABFmABBix/kxQ7WQAGDBgwYMACDNiZJMACLMCAvQJgARZgGTpMFoABAwYMGDBgwICdSQIswAIswIAFWIBl6DBZAAYMGDBgwIABA3YmCbAAC7AACzBgAZahw2QBGLBPtAALMGAVbQI8qBMWbRmmjAAAAABJRU5ErkJggg==';

/**
 * Where the fixtures' images are: line `line`, block `block` (and `part` of a tool result), of
 * `bytes` bytes.
 */
function place(line: number, block: number, bytes: number, part?: number): ImageAt {
  return {
    line_at: line * 1000,
    line_bytes: 900,
    block,
    ...(part === undefined ? {} : { part }),
    bytes,
  };
}

/** A pasted screenshot, shown. */
export const PASTED: Image = {
  media_type: 'image/png',
  bytes: 292,
  width: 160,
  height: 100,
  at: place(1, 1, 292),
};
/** A second pasted image that is no longer in the transcript when it is read. */
export const PASTED_GONE: Image = {
  media_type: 'image/jpeg',
  bytes: 48_000,
  width: 1200,
  height: 800,
  at: place(1, 2, 48_000),
};
/** An image of a type the view does not show (an SVG): no type, no place. */
export const HOSTILE_TYPE: Image = { bytes: 1_200, refused: 'type' };
/** An image over the size limit: no place. */
export const OVERSIZED: Image = {
  media_type: 'image/png',
  bytes: 14 * 1024 * 1024,
  refused: 'size',
};
/** An SVG labelled as a PNG: its bytes are not a PNG's, so no place. */
export const DISGUISED: Image = { media_type: 'image/png', bytes: 900, refused: 'contents' };
/** A small file that decodes to 30,000 × 30,000 pixels: no place. */
export const HUGE: Image = {
  media_type: 'image/png',
  bytes: 4_000,
  width: 30_000,
  height: 30_000,
  refused: 'dimensions',
};
/** A screenshot a tool returned, shown once the call is expanded. */
export const SCREENSHOT: Image = {
  media_type: 'image/png',
  bytes: 292,
  width: 160,
  height: 100,
  at: place(3, 0, 292, 1),
};

/** The data `conversation_image` returns for the fixtures' images, by `imageKey`. */
export function imageData(): Record<string, ImageData> {
  const data: ImageData = { media_type: 'image/png', base64: PICTURE_PNG };
  return { '1000:900:1:-:292': data, '3000:900:0:1:292': data };
}

/** A prompt with every kind of image, then a tool call that returned a screenshot. */
export function imageConversation(): Item[] {
  return [
    {
      id: 'img-p1',
      at_ms: AT,
      kind: 'prompt',
      text: 'Why does the sidebar overlap the list in these?',
      author: { type: 'human' },
      images: [PASTED, PASTED_GONE, HOSTILE_TYPE, OVERSIZED, DISGUISED, HUGE],
    },
    {
      id: 'img-t1',
      at_ms: AT + 60_000,
      kind: 'tool_call',
      tool_use_id: 'toolu_shot',
      name: 'Screenshot',
      input: { description: 'The Agents screen' },
      response: RESPONSE,
      status: 'succeeded',
      output: 'The screenshot\n[image]',
      duration_ms: 900,
      images: [SCREENSHOT],
    },
  ];
}
