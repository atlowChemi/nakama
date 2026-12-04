import { describe, expect, it } from 'vitest';

import type { Attention, AttentionRequest, SessionSummary } from '../../bindings';
import { agoUs, fixture, folder, HOME, summary } from './fixtures';
import {
  answerElsewhereText,
  HELD_MESSAGE_ASK,
  holdNeeds,
  KIND_LABEL,
  needsOf,
  permissionAsk,
  type PermissionNeed,
  type QuestionNeed,
  waitsOf,
} from './needs';

function wait(request: AttentionRequest, secondsAgo: number, agentId: string | null = null) {
  return { request, since: agoUs(secondsAgo), agent_id: agentId, mcp_server: null } as Attention;
}

/** A session that needs you for `waits`, oldest first as the backend sends them. */
function waiting(id: string, waits: Attention[], overrides: Partial<SessionSummary> = {}) {
  return summary(id, {
    status: 'needs_you',
    status_since: waits[0]!.since,
    attention: waits[0]!,
    attentions: waits,
    last_event_kind: 'attention.requested',
    ...overrides,
  });
}

const bash = (command: string): AttentionRequest => ({
  type: 'permission',
  tool_name: 'Bash',
  summary: command,
});

describe('needsOf', () => {
  it('makes one card per waiting session in the fixture, oldest first (AC-2)', () => {
    const needs = needsOf(fixture(), { home: HOME });
    expect(needs.map((need) => need.key.id)).toEqual(['a-question', 'a-perm']);
  });

  it('orders every wait oldest first across sessions, sub-agents included', () => {
    const needs = needsOf([
      waiting('s1', [wait(bash('ls'), 300), wait(bash('pwd'), 60, 'agent-b')]),
      waiting('s2', [wait(bash('make'), 120)]),
      waiting('s3', [wait(bash('cat x'), 600, 'agent-a')]),
    ]);
    expect(needs.map((need) => [need.key.id, need.subAgent, need.sinceUs])).toEqual([
      ['s3', true, agoUs(600)],
      ['s1', false, agoUs(300)],
      ['s2', false, agoUs(120)],
      ['s1', true, agoUs(60)],
    ]);
    // Every card has its own id, so a session's two waits are two cards.
    expect(new Set(needs.map((need) => need.id)).size).toBe(4);
  });

  it('breaks ties by session, then the main agent before its sub-agents', () => {
    const needs = needsOf([
      waiting('b', [wait(bash('x'), 60)]),
      waiting('a', [wait(bash('y'), 60, 'sub'), wait(bash('z'), 60)]),
    ]);
    expect(needs.map((need) => [need.key.id, need.subAgent])).toEqual([
      ['a', false],
      ['a', true],
      ['b', false],
    ]);
  });

  it('leaves out sessions that do not need you, even with a stale wait on them', () => {
    const answered = waiting('answered', [wait(bash('ls'), 60)], { status: 'working' });
    expect(needsOf([answered, summary('idle'), summary('ended', { status: 'ended' })])).toEqual([]);
  });

  it('falls back to the oldest wait when the list of waits is empty', () => {
    const only = wait(bash('ls'), 60);
    const session = waiting('old', [only], { attentions: [] });
    expect(waitsOf(session)).toEqual([only]);
  });

  it('gives a permission card its fields: kind, ask, command, project, app, title, link', () => {
    const session = waiting('perm', [wait(bash('cargo add serde'), 240)], {
      ...folder(`${HOME}/work/alpha`),
      title: 'Hook helper',
      launcher: { kind: 'terminal', name: 'Terminal' },
    });
    const [need] = needsOf([session], { home: HOME });
    expect(need).toEqual<PermissionNeed>({
      id: 'claude-code:perm#',
      key: { source: 'claude-code', id: 'perm' },
      kind: 'permission',
      sinceUs: agoUs(240),
      project: 'alpha',
      projectPath: '~/work/alpha',
      tool: null,
      launcher: 'Terminal',
      title: 'Hook helper',
      subAgent: false,
      agentId: null,
      href: '#/agents/claude-code/perm',
      ask: 'Wants to run Bash',
      summary: 'cargo add serde',
      lang: 'bash',
      message: null,
    });
  });

  it('makes a held message a card of its own kind, never a permission (Q86, PRD 09 AC-8)', () => {
    const held: AttentionRequest = {
      type: 'held_message',
      message: 'A message from another session needs your approval',
    };
    const session = waiting('held', [wait(bash('ls'), 120), wait(held, 60)]);
    const needs = needsOf([session]);
    expect(needs.map((need) => need.kind)).toEqual(['permission', 'held_message']);
    expect(needs[1]).not.toHaveProperty('ask');
    expect(KIND_LABEL.held_message).toBe('Held message');
    expect(HELD_MESSAGE_ASK).toBe(
      'A message from another session needs your approval in the session',
    );
  });

  it('shows the agent’s message only when a permission has no summary', () => {
    const request: AttentionRequest = {
      type: 'permission',
      tool_name: null,
      summary: '  ',
      message: 'Claude needs your permission',
    };
    const [need] = needsOf([waiting('p', [wait(request, 10)])]);
    expect(need).toMatchObject({
      ask: 'Wants permission',
      summary: null,
      message: 'Claude needs your permission',
    });
    const [withSummary] = needsOf([
      waiting('q', [wait({ ...request, tool_name: 'Edit', summary: 'src/a.rs' }, 10)]),
    ]);
    expect(withSummary).toMatchObject({ ask: 'Wants to run Edit', message: null });
  });

  it('highlights a Bash command only: a path or a missing summary stays plain (CNV-7)', () => {
    const request: AttentionRequest = { type: 'permission', tool_name: 'Bash', summary: 'ls -la' };
    const [command] = needsOf([waiting('b', [wait(request, 10)])]);
    expect(command).toMatchObject({ summary: 'ls -la', lang: 'bash' });
    const [path] = needsOf([
      waiting('e', [wait({ ...request, tool_name: 'Edit', summary: 'src/a.rs' }, 10)]),
    ]);
    expect(path).toMatchObject({ summary: 'src/a.rs', lang: null });
    const [none] = needsOf([waiting('n', [wait({ ...request, summary: null }, 10)])]);
    expect(none).toMatchObject({ summary: null, lang: null });
  });

  it('gives a question card the question and the agent’s own options', () => {
    const request: AttentionRequest = {
      type: 'question',
      origin: 'ask_user_question',
      question: 'Which name?',
      options: [
        { label: 'stream', description: 'Matches the crate' },
        { label: ' ', description: null },
        { label: 'feed' },
      ],
      multi_select: true,
    };
    const [need] = needsOf([waiting('q', [wait(request, 30)])], { home: HOME });
    expect(need).toMatchObject<Partial<QuestionNeed>>({
      kind: 'question',
      question: 'Which name?',
      options: [{ label: 'stream', description: 'Matches the crate' }, { label: 'feed' }],
      multiSelect: true,
      mcpServer: null,
      launcher: null,
    });
  });

  it('names the MCP server of a form, and only for a form', () => {
    const form: Attention = {
      request: { type: 'question', origin: 'mcp_elicitation', question: 'Sign in?' },
      since: agoUs(5),
      agent_id: null,
      mcp_server: 'tracker',
    };
    const [need] = needsOf([waiting('m', [form])]);
    expect(need).toMatchObject({ kind: 'question', mcpServer: 'tracker', options: [] });
    const [plain] = needsOf([
      waiting('n', [
        { ...form, request: { type: 'question', origin: 'end_of_turn', question: 'Go?' } },
      ]),
    ]);
    expect(plain).toMatchObject({ mcpServer: null, multiSelect: false });
  });

  it('titles a card as its row: the latest prompt without a title, then Untitled session', () => {
    const [prompted, untitled] = needsOf([
      waiting('p', [wait(bash('a'), 20)], { title: null, last_prompt_preview: 'Fix the test' }),
      waiting('u', [wait(bash('b'), 10)], { title: '  ', last_prompt_preview: null }),
    ]);
    expect(prompted?.title).toBe('Fix the test');
    expect(untitled?.title).toBe('Untitled session');
  });

  it('names a session with no project folder as Projects does', () => {
    const [need] = needsOf([waiting('x', [wait(bash('a'), 20)], folder(null))]);
    expect(need).toMatchObject({ project: 'No project folder', projectPath: null });
  });
});

/** A session in alpha asking to run `ls`, reported by `tool`. */
const asking = (tool: SessionSummary['tool']) =>
  waiting('tool', [wait(bash('ls'), 60)], { ...folder(`${HOME}/work/alpha`), tool });

describe('the tool on a Needs you card (HOM-5)', () => {
  it('names the tool only when it is not Claude Code', () => {
    expect(needsOf([asking({ kind: 'claude_code' })], { home: HOME })[0]?.tool).toBeNull();
    expect(
      needsOf([asking({ kind: 'other_agent', name: 'Cursor' })], { home: HOME })[0]?.tool,
    ).toEqual({ name: 'Cursor', description: null });
  });
});

describe('copy', () => {
  it('says where to answer until replies land', () => {
    expect(answerElsewhereText('Claude Desktop')).toBe(
      'Answer in Claude Desktop for now. Answering from Nakama comes in a later version.',
    );
    expect(answerElsewhereText(null)).toBe(
      'Answer in the app the session runs in for now. Answering from Nakama comes in a later version.',
    );
  });

  it('asks to run the tool, or for permission when the tool is unknown', () => {
    expect(permissionAsk('Bash')).toBe('Wants to run Bash');
    expect(permissionAsk('')).toBe('Wants permission');
    expect(permissionAsk(undefined)).toBe('Wants permission');
  });
});

describe('holdNeeds', () => {
  const [older, newer] = needsOf(fixture());
  const fresh = needsOf([waiting('fresh', [wait(bash('ls'), 1)])])[0]!;

  it('shows exactly the live waits without a hold', () => {
    const shown = holdNeeds([], [older!, newer!], false);
    expect(holdNeeds(shown, [newer!], false)).toEqual([{ need: newer, answered: false }]);
  });

  it('while held, keeps answered cards in place and appends new ones', () => {
    const shown = holdNeeds([], [older!, newer!], false);
    expect(holdNeeds(shown, [newer!, fresh], true)).toEqual([
      { need: older, answered: true },
      { need: newer, answered: false },
      { need: fresh, answered: false },
    ]);
  });

  it("keeps a held message apart from its agent's permission, and two held messages apart", () => {
    const held = (secondsAgo: number) =>
      wait({ type: 'held_message', message: 'A message from another session' }, secondsAgo);
    const both = needsOf([waiting('s', [wait(bash('ls'), 90), held(60), held(30)])]);
    expect(both.map((need) => need.kind)).toEqual(['permission', 'held_message', 'held_message']);
    expect(new Set(both.map((need) => need.id)).size).toBe(3);

    // The permission is answered while the hold is on: only its card is marked answered.
    const [permission, first, second] = both;
    const shown = holdNeeds([], both, false);
    expect(holdNeeds(shown, [first!, second!], true)).toEqual([
      { need: permission, answered: true },
      { need: first, answered: false },
      { need: second, answered: false },
    ]);
    // And when a held message is let through, the other stays.
    expect(holdNeeds(shown, [permission!, second!], true)).toEqual([
      { need: permission, answered: false },
      { need: first, answered: true },
      { need: second, answered: false },
    ]);
  });
});
