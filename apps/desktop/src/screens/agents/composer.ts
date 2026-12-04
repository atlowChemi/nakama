/**
 * The conversation's composer, in words (RPL-4, PRD 09 FR-10 to FR-13): what it says, why
 * messaging is unavailable, and where each message it sent is.
 */
import type { MessagingError, SessionSummary } from '../../bindings';
import type { Delivery } from '../../replies/delivery';

export const COMPOSER_TEXT = {
  label: 'Message this session',
  helper:
    'Arrives as a message from another session. It can’t approve permissions; use the cards for those.',
  send: 'Send',
  sending: 'Sending…',
  unavailable: 'Messaging unavailable',
  mark: 'Sent from Nakama',
  /** The session waits on Claude Code's own question: a message queues behind it (RPL-P3). */
  question: 'The session is waiting on a question. Your message arrives after it is answered.',
  /** The post failed after reaching the session: it may have taken the message. */
  uncertain: 'The session may not have taken your message. It shows as delivered if it arrives.',
  /** The draft is longer than {@link MAX_MESSAGE_CHARS}. */
  tooLong: 'Messages are limited to 20,000 characters.',
} as const;

/** The longest message the composer sends, in characters. */
export const MAX_MESSAGE_CHARS = 20_000;

/**
 * How far back a composer opened again follows what Nakama sent to its session: an hour, long
 * past the time a message takes to be Not delivered, so a message's last state is seen on coming back.
 */
export const FOLLOW_BACK_MS = 60 * 60 * 1000;

/** What a message says while the transcript cannot be read: its delivery cannot be checked. */
export const UNCHECKED_TEXT = 'Delivery can’t be checked: the transcript can’t be read';

/** What each delivery state says. */
export const DELIVERY_TEXT: Readonly<Record<Delivery, string>> = {
  sent: 'Sent',
  waiting: 'Waiting: the session takes it when it’s free',
  delivered: 'Delivered',
  not_delivered: 'Not delivered: the session did not show it within 5 minutes',
};

/** Why a session that is not known to run cannot be messaged. */
export function notLiveReason(session: SessionSummary): string {
  return session.process?.liveness === 'unknown'
    ? 'Nakama can’t confirm the session is running.'
    : 'The session is not running.';
}

/** Why the session cannot be messaged, as the line under "Messaging unavailable" (FR-13). */
export function unavailableReason(error: MessagingError): string {
  switch (error.kind) {
    case 'unavailable':
      return 'Sessions cannot be read right now.';
    case 'no_session':
      return 'Nakama no longer has this session.';
    case 'not_claude_code':
      return 'Only Claude Code sessions take messages.';
    case 'not_live':
      return 'The session is not running.';
    case 'no_socket':
      return 'The session did not report an inbox Nakama can post to.';
    case 'wrong_session':
      return 'The inbox the session reported is not its own.';
    case 'socket_missing':
      return 'The session’s inbox is gone.';
    case 'not_a_socket':
      return 'The inbox the session reported is not one Nakama can use.';
    case 'not_accepting':
      return 'The session is not accepting messages.';
    case 'timed_out':
      return 'The session did not take the message in time.';
    case 'empty':
      return 'Write a message first.';
    case 'too_long':
      return COMPOSER_TEXT.tooLong;
    case 'write_failed':
      return COMPOSER_TEXT.uncertain;
    case 'failed':
      return 'Nakama could not post the message.';
  }
  return 'Nakama could not post the message.';
}

/**
 * Whether a failed send means the session cannot be messaged at all, rather than this one
 * message failing: the composer then shows Messaging unavailable and keeps the text.
 */
export function makesUnavailable(error: MessagingError): boolean {
  return error.kind !== 'empty' && error.kind !== 'too_long' && !mayHaveArrived(error);
}

/**
 * Whether the session may have taken a message despite `error`: the post timed out, or failed
 * while writing. The backend keeps its record, so the composer follows it as sent. Any other
 * error, `failed` included, means nothing was written.
 */
export function mayHaveArrived(error: MessagingError): boolean {
  return error.kind === 'timed_out' || error.kind === 'write_failed';
}

const KINDS: ReadonlySet<string> = new Set([
  'unavailable',
  'no_session',
  'not_claude_code',
  'not_live',
  'no_socket',
  'empty',
  'wrong_session',
  'socket_missing',
  'not_a_socket',
  'not_accepting',
  'timed_out',
  'too_long',
  'failed',
  'write_failed',
]);

/** Whether a rejection is a `MessagingError`. */
export function isMessagingError(cause: unknown): cause is MessagingError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    typeof cause.kind === 'string' &&
    KINDS.has(cause.kind)
  );
}

/**
 * Whether the composer shows at all: only for a Claude Code session (others take no messages)
 * that has not ended.
 */
export function offersComposer(session: SessionSummary): boolean {
  return session.key.source === 'claude-code' && session.status !== 'ended';
}

/** Whether the session's process runs, as far as Nakama follows it: only then can it be messaged. */
export function isLive(session: SessionSummary): boolean {
  return session.key.source === 'claude-code' && session.process?.liveness === 'running';
}

/** Whether the main agent waits on Claude Code's own question, which a message cannot answer. */
export function waitsOnQuestion(session: SessionSummary): boolean {
  return session.attentions.some(
    (wait) =>
      wait.agent_id === null &&
      wait.request.type === 'question' &&
      wait.request.origin === 'ask_user_question',
  );
}
