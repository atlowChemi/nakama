import { describe, expect, it } from 'vitest';

import type { PendingPermission } from '../bindings';
import {
  answerInSessionText,
  decidableId,
  decidedFor,
  failureOf,
  heldFor,
  keepsDecisions,
  NO_ATTEMPTS,
  type PermissionWait,
  replyNote,
  replyOf,
  showsDecisions,
  waitKey,
} from './permissions';

const session = { source: 'claude-code', id: 's1' } as const;

const wait: PermissionWait = { id: 'claude-code:s1#', key: session, agentId: null, sinceUs: 100 };

/** A request held for the wait that began at `waitUs`: by default, `wait`'s. */
function request(
  id: string,
  asked: number,
  agent: string | null = null,
  waitUs = wait.sinceUs,
): PendingPermission {
  return { id, session, agent_id: agent, tool_name: 'Bash', asked, wait: waitUs };
}

describe('heldFor', () => {
  it('finds the newest request of the same session and agent held for the wait', () => {
    const pending = [
      request('old', 50, null, 50),
      request('a', 100),
      request('b', 150),
      request('sub', 200, 'agent-1'),
      { ...request('other', 300), session: { source: 'claude-code', id: 's2' } } as const,
    ];
    expect(heldFor(wait, pending)?.id).toBe('b');
    expect(heldFor({ ...wait, agentId: 'agent-1' }, pending)?.id).toBe('sub');
    expect(heldFor({ ...wait, sinceUs: 400 }, pending)).toBeNull();
    expect(heldFor({ ...wait, sinceUs: 50 }, pending)?.id).toBe('old');
  });

  it('never gives a card the agent’s next request, held for a newer wait', () => {
    // The card still shows the wait that began at 100; the agent has since asked again.
    const next = [request('next', 300, null, 300)];
    expect(heldFor(wait, next)).toBeNull();
    expect(replyOf(wait, next, [])).toEqual({ state: 'session' });
    expect(decidableId(replyOf(wait, next, []))).toBeNull();
    // Nor what was decided on it.
    expect(decidedFor(wait, [{ request: next[0]!, choice: 'allow' }])).toBeNull();
  });
});

describe('replyOf', () => {
  it('offers Allow once and Deny while the request is held', () => {
    const reply = replyOf(wait, [request('a', 120)], []);
    expect(reply).toEqual({ state: 'held', id: 'a' });
    expect(showsDecisions(reply)).toBe(true);
    expect(decidableId(reply)).toBe('a');
    expect(replyNote(reply, 'Terminal')).toBe('Also asking in the session');
  });

  it('says to answer in the session when nothing is held', () => {
    const reply = replyOf(wait, [], []);
    expect(reply).toEqual({ state: 'session' });
    expect(showsDecisions(reply)).toBe(false);
    expect(decidableId(reply)).toBeNull();
    expect(replyNote(reply, 'Terminal')).toBe(answerInSessionText('Terminal'));
    expect(replyNote(reply, null)).toBe(
      'Answer in the session. Nakama is not holding this request.',
    );
  });

  it('remembers what was decided for the wait, and only for it', () => {
    const decided = [{ request: request('a', 120), choice: 'deny' as const }];
    const reply = replyOf(wait, [], decided);
    expect(reply).toEqual({ state: 'decided', choice: 'deny' });
    // The buttons stay, inert.
    expect(keepsDecisions(reply)).toBe(true);
    expect(decidableId(reply)).toBeNull();
    // A newer wait of the same card is another.
    expect(replyOf({ ...wait, sinceUs: 200 }, [request('n', 250, null, 200)], decided)).toEqual({
      state: 'held',
      id: 'n',
    });
    // So is a newer request of the same wait.
    expect(replyOf(wait, [request('b', 150)], decided)).toEqual({ state: 'held', id: 'b' });
    // Another agent's decision is not this wait's.
    expect(decidedFor({ ...wait, agentId: 'agent-1' }, decided)).toBeNull();
  });

  it('shows a choice on its way, and failures', () => {
    const pending = [request('a', 120)];
    const sending = { ...NO_ATTEMPTS, sending: new Map([['a', 'allow' as const]]) };
    const reply = replyOf(wait, pending, [], sending);
    expect(reply).toEqual({ state: 'sending', id: 'a', choice: 'allow' });
    expect(showsDecisions(reply)).toBe(true);
    expect(decidableId(reply)).toBeNull();

    const failed = {
      ...NO_ATTEMPTS,
      failed: new Map([['a', 'failed' as const]]),
      waits: new Map([['a', waitKey(wait)]]),
    };
    const retry = replyOf(wait, pending, [], failed);
    expect(retry).toEqual({ state: 'failed', id: 'a', failure: 'failed' });
    expect(decidableId(retry)).toBe('a');
    expect(replyNote(retry, null)).toBe(
      'Could not send your answer. Try again, or answer in the session.',
    );

    // Answered in the session first: the request is gone, and the card says so.
    const gone = { ...failed, failed: new Map([['a', 'not_pending' as const]]) };
    const late = replyOf(wait, [], [], gone);
    expect(late).toEqual({ state: 'failed', id: 'a', failure: 'not_pending' });
    expect(showsDecisions(late)).toBe(false);
    expect(decidableId(late)).toBeNull();
    expect(replyNote(late, null)).toBe('Already answered in the session.');
  });
});

describe('failureOf', () => {
  it('reads the command’s rejection', () => {
    expect(failureOf({ kind: 'not_pending' })).toBe('not_pending');
    expect(failureOf(new Error('no backend'))).toBe('failed');
    expect(failureOf('a string')).toBe('failed');
    expect(failureOf(null)).toBe('failed');
  });
});
