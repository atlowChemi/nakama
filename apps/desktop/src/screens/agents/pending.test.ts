import { describe, expect, it } from 'vitest';

import type { Attention, Item, SessionSummary } from '../../bindings';
import { agoUs, summary } from '../home/fixtures';
import {
  askedAtTheEnd,
  askerText,
  HELD_MESSAGE,
  isHeldMessage,
  isPendingQuestion,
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

describe('askedAtTheEnd', () => {
  it('holds for a question the main agent asks mid-turn', () => {
    expect(askedAtTheEnd(waiting(wait(QUESTION)))).toBe(true);
  });

  it('does not hold for a sub-agent, an end-of-turn question or a permission', () => {
    expect(askedAtTheEnd(waiting(wait(QUESTION, 'agent-1')))).toBe(false);
    expect(askedAtTheEnd(waiting(wait({ ...QUESTION, origin: 'end_of_turn' })))).toBe(false);
    expect(askedAtTheEnd(waiting(wait(PERMISSION)))).toBe(false);
    expect(askedAtTheEnd(summary('s1'))).toBe(false);
  });
});

const asked = (question: string) => ({ question, multi_select: false, options: [] });

const transcriptQuestion = (
  state: 'pending' | 'skipped',
  questions = [asked('Which name?')],
): Item => ({
  id: 'q1',
  kind: 'question',
  tool_use_id: 't1',
  questions,
  outcome: { state },
  response: { message_id: null, model: null },
});

describe('isPendingQuestion', () => {
  it('holds only while the transcript waits for the answer', () => {
    expect(isPendingQuestion(transcriptQuestion('pending'))).toBe(true);
    expect(isPendingQuestion(transcriptQuestion('skipped'))).toBe(false);
    // Several questions: the card at the end shows only the first, so this one stays.
    expect(isPendingQuestion(transcriptQuestion('pending', [asked('A?'), asked('B?')]))).toBe(
      false,
    );
    expect(isPendingQuestion({ id: 'n', kind: 'notice', text: 'x' })).toBe(false);
  });
});
