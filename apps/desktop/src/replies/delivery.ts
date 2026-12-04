/**
 * Where a message Nakama sent is (RPL-4, PRD 09 FR-10), read from the session's open
 * conversation: the socket answers nothing, so the transcript is the only witness.
 *
 * - **Sent:** the session's inbox took it, and the transcript shows nothing of it yet.
 * - **Waiting:** a `queue-operation` `enqueue` with its text: the session is busy, or waits on
 *   an `AskUserQuestion`, and takes it after (RPL-P3).
 * - **Delivered:** an inbox prompt the backend marked as Nakama's (`sent_from_nakama`) with its
 *   text: a peer `user` line, or a `queued_command` attachment mid-turn.
 * - **Not delivered:** {@link NOT_DELIVERED_AFTER_MS} passed with neither. A message that arrives
 *   later still turns Delivered.
 *
 * Shared by the composer and by quick replies that send a message (RPL-5).
 */
import type { Item, QueuedPrompt } from '../bindings';

/**
 * How long a message may show nothing in the transcript before it is Not delivered: Claude
 * Code's documented `dialogExpiry` default, after which Claude Desktop drops a message it held
 * for approval unseen (probe RPL-P2). A session that takes the message shows it at once, and a
 * busy one queues it at once (Waiting), so only a held or lost message gets this far.
 */
export const NOT_DELIVERED_AFTER_MS = 5 * 60 * 1000;

/** How much earlier than Nakama's record the transcript may date a message (as the backend). */
export const MATCH_SKEW_MS = 5000;

export type Delivery = 'sent' | 'waiting' | 'delivered' | 'not_delivered';

/** A message Nakama sent, as {@link deliveries} matches it. */
export interface SentText {
  /** The text, as posted. */
  readonly text: string;
  /** When Nakama recorded it, just before posting, in milliseconds since the Unix epoch. */
  readonly atMs: number;
}

/** Whether a transcript dated `atMs` (or undated) can be the message sent at `sentAtMs`. */
function after(atMs: number | null | undefined, sentAtMs: number): boolean {
  return atMs === null || atMs === undefined || atMs >= sentAtMs - MATCH_SKEW_MS;
}

/** The inbox prompts the backend marked as Nakama's, in order: their text and time. */
function delivered(items: readonly Item[]): { text: string; atMs: number | null }[] {
  const found: { text: string; atMs: number | null }[] = [];
  for (const item of items) {
    if (item.kind !== 'prompt' || item.author.type !== 'inbox' || !item.author.sent_from_nakama) {
      continue;
    }
    found.push({ text: item.text.trim(), atMs: item.author.sent_at_ms ?? item.at_ms ?? null });
  }
  return found;
}

/**
 * Each of `sent`'s delivery, in order, read from the conversation's `items` and `queued`
 * prompts at `nowMs`. Each transcript line answers one message at most: two messages with the
 * same text take two lines, the older message the older line.
 */
export function deliveries(
  sent: readonly SentText[],
  items: readonly Item[],
  queued: readonly QueuedPrompt[],
  nowMs: number,
): Delivery[] {
  const lines = delivered(items);
  const waiting = queued.map((prompt) => ({
    text: prompt.text.trim(),
    atMs: prompt.at_ms ?? null,
  }));
  const claim = (pool: { text: string; atMs: number | null }[], message: SentText): boolean => {
    const text = message.text.trim();
    const at = pool.findIndex((line) => line.text === text && after(line.atMs, message.atMs));
    if (at < 0) return false;
    pool.splice(at, 1);
    return true;
  };
  return sent.map((message) => {
    if (claim(lines, message)) return 'delivered';
    if (claim(waiting, message)) return 'waiting';
    return nowMs - message.atMs >= NOT_DELIVERED_AFTER_MS ? 'not_delivered' : 'sent';
  });
}
