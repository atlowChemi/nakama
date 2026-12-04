import { describe, expect, it } from 'vitest';

import type { Item, QueuedPrompt } from '../bindings';
import { deliveries, MATCH_SKEW_MS, NOT_DELIVERED_AFTER_MS } from './delivery';

const SENT_AT = 1_800_000_000_000;

function inbox(id: string, text: string, ours: boolean, sentAtMs?: number): Item {
  return {
    id,
    at_ms: SENT_AT + 500,
    kind: 'prompt',
    text,
    author: { type: 'inbox', sent_from_nakama: ours, sent_at_ms: sentAtMs ?? null },
  };
}

function queued(text: string, atMs: number | null = SENT_AT + 100): QueuedPrompt {
  return { text, at_ms: atMs };
}

describe('deliveries (RPL-4, FR-10)', () => {
  const hello = { text: 'Hello', atMs: SENT_AT };

  it('is Sent until the transcript shows the message', () => {
    expect(deliveries([hello], [], [], SENT_AT + 1000)).toEqual(['sent']);
  });

  it('is Delivered by the inbox prompt the backend marked as Nakama’s', () => {
    expect(deliveries([hello], [inbox('p1', 'Hello', true)], [], SENT_AT + 1000)).toEqual([
      'delivered',
    ]);
    expect(deliveries([hello], [inbox('p1', ' Hello\n', true)], [], SENT_AT + 1000)).toEqual([
      'delivered',
    ]);
  });

  it('does not take another session’s message, or an older one, for it', () => {
    expect(deliveries([hello], [inbox('p1', 'Hello', false)], [], SENT_AT + 1000)).toEqual([
      'sent',
    ]);
    const older = inbox('p1', 'Hello', true, SENT_AT - MATCH_SKEW_MS - 1);
    expect(deliveries([hello], [older], [], SENT_AT + 1000)).toEqual(['sent']);
  });

  it('is Waiting while the session’s queue holds its text', () => {
    expect(deliveries([hello], [], [queued('Hello')], SENT_AT + 1000)).toEqual(['waiting']);
    expect(deliveries([hello], [], [queued('Hello', null)], SENT_AT + 1000)).toEqual(['waiting']);
  });

  it('is Delivered rather than Waiting once both show', () => {
    expect(
      deliveries([hello], [inbox('p1', 'Hello', true)], [queued('Hello')], SENT_AT + 1000),
    ).toEqual(['delivered']);
  });

  it('is Not delivered after the timeout, and still turns Delivered later', () => {
    const late = SENT_AT + NOT_DELIVERED_AFTER_MS;
    expect(deliveries([hello], [], [], late - 1)).toEqual(['sent']);
    expect(deliveries([hello], [], [], late)).toEqual(['not_delivered']);
    expect(deliveries([hello], [inbox('p1', 'Hello', true)], [], late)).toEqual(['delivered']);
  });

  it('never times out a message waiting in the queue', () => {
    expect(
      deliveries([hello], [], [queued('Hello')], SENT_AT + 3 * NOT_DELIVERED_AFTER_MS),
    ).toEqual(['waiting']);
  });

  it('answers two messages with the same text with two lines, oldest first', () => {
    const again = { text: 'Hello', atMs: SENT_AT + 2000 };
    expect(deliveries([hello, again], [inbox('p1', 'Hello', true)], [], SENT_AT + 3000)).toEqual([
      'delivered',
      'sent',
    ]);
    expect(
      deliveries(
        [hello, again],
        [inbox('p1', 'Hello', true), inbox('p2', 'Hello', true)],
        [],
        SENT_AT + 3000,
      ),
    ).toEqual(['delivered', 'delivered']);
  });
});
