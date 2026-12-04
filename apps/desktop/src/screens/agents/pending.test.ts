import { describe, expect, it } from 'vitest';

import type { Attention, Item, SessionSummary } from '../../bindings';
import { agoUs, summary } from '../home/fixtures';
import {
  answerInTheSessionText,
  askedAtTheEnd,
  askerText,
  HELD_MESSAGE,
  isHeldMessage,
  pendingAsks,
} from './pending';

function wait(request: Attention['request'], agentId: string | null = null, ago = 60): Attention {
  return { request, since: agoUs(ago), agent_id: agentId, mcp_server: null };
}

function waiting(...attentions: Attention[]): SessionSummary {
  return summary('s1', {
    status: 'needs_you',
    attention: attentions[0] ?? null,
    attentions,
  });
}

const PERMISSION: Attention['request'] = {
  type: 'permission',
  tool_name: 'Bash',
  summary: 'cargo test',
};
const QUESTION: Attention['request'] = {
  type: 'question',
  origin: 'ask_user_question',
  question: 'Which name?',
  options: [{ label: 'Short' }, { label: 'Long', description: 'Spelled out' }],
};

describe('pendingAsks', () => {
  it('has none unless the session needs you', () => {
    expect(pendingAsks(summary('s1'))).toEqual([]);
    expect(pendingAsks({ ...waiting(wait(PERMISSION)), status: 'working' })).toEqual([]);
  });

  it('says what each wait asks, oldest first, as Home does', () => {
    const asks = pendingAsks(waiting(wait(PERMISSION, null, 30), wait(QUESTION, 'agent-1', 90)));
    expect(asks.map((ask) => ask.kind)).toEqual(['question', 'permission']);
    const [question, permission] = asks;
    expect(question).toMatchObject({ subAgent: true, question: 'Which name?' });
    expect(question?.kind === 'question' && question.options.map((o) => o.label)).toEqual([
      'Short',
      'Long',
    ]);
    expect(permission).toMatchObject({ ask: 'Wants to run Bash', summary: 'cargo test' });
  });

  it('tells the held-message reminder from a permission (Q86)', () => {
    const [held] = pendingAsks(waiting(wait({ type: 'permission', message: HELD_MESSAGE })));
    expect(held?.kind).toBe('held_message');
    expect(held).not.toHaveProperty('ask');

    // Any other reminder text, or one with a tool, is still a permission.
    for (const request of [
      { type: 'permission', message: 'Claude needs your permission' },
      { type: 'permission', tool_name: 'Bash', message: HELD_MESSAGE },
    ] as const) {
      expect(pendingAsks(waiting(wait(request)))[0]?.kind).toBe('permission');
    }
  });

  it('takes the held-message kind of its own once the schema has it', () => {
    expect(isHeldMessage({ type: 'held_message' })).toBe(true);
    expect(isHeldMessage({ type: 'question' })).toBe(false);
  });
});

describe('askerText', () => {
  it('names who asks', () => {
    const [main, sub] = pendingAsks(
      waiting(wait(PERMISSION, null, 90), wait(PERMISSION, 'agent-1', 30)),
    );
    expect(askerText(main!, { tool: null })).toBe('Claude is asking');
    expect(askerText(sub!, { tool: null })).toBe('A sub-agent is asking');
    expect(askerText(main!, { tool: { kind: 'other_agent', name: 'OpenCode' } })).toBe(
      'The agent is asking',
    );
  });
});

const asked = (question: string) => ({ question, multi_select: false, options: [] });

function transcriptQuestion(
  id: string,
  state: 'pending' | 'skipped' = 'pending',
  questions = [asked('Which name?')],
): Item {
  return {
    id,
    kind: 'question',
    tool_use_id: `call-${id}`,
    questions,
    outcome: { state },
    response: { message_id: null, model: null },
  };
}

const named = (id: string, agentId: string | null = null): Attention => ({
  ...wait(QUESTION, agentId),
  tool_use_id: `call-${id}`,
});

describe('askedAtTheEnd', () => {
  // An older question that never got a result, the one waited on, then a notice.
  const items: Item[] = [
    transcriptQuestion('old'),
    transcriptQuestion('now'),
    { id: 'n', kind: 'notice', text: 'x' },
  ];

  it('gives way for the question the main agent waits on, by its call', () => {
    expect([...askedAtTheEnd(waiting(named('old')), items)]).toEqual(['old']);
    expect([...askedAtTheEnd(waiting(named('now')), items)]).toEqual(['now']);
  });

  it('takes the last pending question when the wait names no call', () => {
    expect([...askedAtTheEnd(waiting(wait(QUESTION)), items)]).toEqual(['now']);
  });

  it('keeps every card for a sub-agent, an end-of-turn question or a permission', () => {
    for (const session of [
      waiting(named('now', 'agent-1')),
      waiting(wait({ ...QUESTION, origin: 'end_of_turn' })),
      waiting(wait(PERMISSION)),
      summary('s1'),
    ]) {
      expect(askedAtTheEnd(session, items).size).toBe(0);
    }
  });

  it('keeps the card of a question answered, or of a call that asks several', () => {
    const answered = [transcriptQuestion('now', 'skipped')];
    expect(askedAtTheEnd(waiting(named('now')), answered).size).toBe(0);
    const several = [transcriptQuestion('now', 'pending', [asked('A?'), asked('B?')])];
    expect(askedAtTheEnd(waiting(named('now')), several).size).toBe(0);
    expect(askedAtTheEnd(waiting(wait(QUESTION)), several).size).toBe(0);
  });
});

describe('answerInTheSessionText', () => {
  it('names where to answer', () => {
    expect(answerInTheSessionText('Ghostty')).toMatch(/^Answer in Ghostty for now/);
    expect(answerInTheSessionText(null)).toMatch(/^Answer in the session for now/);
  });
});
