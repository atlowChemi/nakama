import type { AnswerError, QuestionOrigin, SessionKey } from '../bindings';
import { ALSO_ASKING, ANSWERED_IN_SESSION, SENT, sendFailedText } from './permissions';

/**
 * Answering a question from Nakama (RPL-5, PRD 09 FR-14 and FR-15). A question that ends the turn
 * is answered by the user's next message, so its options are buttons that send the picked one to
 * the session as a message (`answer_question`). Claude Code's own questions (`AskUserQuestion`)
 * are not answered by a message: when Nakama holds the call (Q84, `answer_held_question`), a
 * picked option answers it, and the session asks too; otherwise, as MCP forms, their options show
 * with "Answer in the session", and Open conversation. Pure functions, so the components only
 * render.
 */

/** A question card's wait, as answering it needs. */
export interface QuestionWait {
  /** The card's id: its session and agent. */
  readonly id: string;
  readonly key: SessionKey;
  /** The sub-agent that waits; null for the main agent. */
  readonly agentId: string | null;
  /** When the wait began, in epoch microseconds. */
  readonly sinceUs: number;
  readonly origin: QuestionOrigin;
  /** Whether the session's process runs, as far as Nakama follows it. */
  readonly live: boolean;
  /**
   * Whether the session skips permission prompts: it would hold a message from Nakama until the
   * user approves it there, and Claude Desktop lets it expire unseen (Q85).
   */
  readonly skipsPrompts: boolean;
  readonly options: readonly { readonly label: string }[];
}

/** Why an answer was not sent, as the card tells it. */
export type AnswerFailure = AnswerError['kind'] | 'empty' | 'too_long';

/**
 * How a question card can be answered:
 * - `options`: its options send the picked one to the session: as a message, or, with `held`,
 *   as the answer to the `AskUserQuestion` call Nakama holds (Q84);
 * - `sending`: `option` is on its way, and the buttons wait;
 * - `sent`: `option` was sent, and the buttons are gone, for this wait only;
 * - `failed`: nothing was sent; the buttons stay to try again only when `failure` is `failed`,
 *   `unavailable`, or (words for "Other") `empty` or `too_long`;
 * - `session`: answer in the session (FR-15): its options show, but do nothing.
 */
export type QuestionReply =
  | { readonly state: 'options'; readonly held: string | null }
  | { readonly state: 'sending'; readonly option: string; readonly held?: string | null }
  | { readonly state: 'sent'; readonly option: string }
  | { readonly state: 'failed'; readonly failure: AnswerFailure }
  | { readonly state: 'session' };

/** What answering a wait from here did, kept by its {@link waitKey}. */
export type Answered = Exclude<QuestionReply, { state: 'options' } | { state: 'session' }>;

/** The note on a question answered only in the session (FR-15). */
export const ANSWER_IN_SESSION = 'Answer in the session';

/** The note beside options that send. */
export const SENDS_A_MESSAGE = 'Sends your choice to the session as a message.';

/** The note when Nakama cannot reach the session. */
export const CANNOT_MESSAGE = 'Nakama cannot message this session. Answer in the session.';

/** How much of an answer in words "Sent “…”" quotes; a longer one is cut with "…". */
const SENT_QUOTE_CHARS = 80;

/** What a question card shows once an option, or an answer in words, was sent: "Sent “Commit”". */
export function sentLabel(option: string): string {
  const chars = Array.from(option);
  const quoted =
    chars.length > SENT_QUOTE_CHARS ? `${chars.slice(0, SENT_QUOTE_CHARS - 1).join('')}…` : option;
  return `Sent “${quoted}”`;
}

/**
 * "Other" (Q84, the user's decision): a held `AskUserQuestion` also takes the user's own words,
 * as Claude Code's own picker offers, sent as typed (`answer_held_question_in_words`).
 */
export const OTHER = 'Other';
/** The field's label. */
export const OTHER_FIELD = 'Your answer';
/** The button that sends it. */
export const OTHER_SEND = 'Send';
/** The most characters an answer in words takes: the backend's cap, as for a message. */
export const OTHER_MAX_CHARS = 20_000;
/** Under the field once the words are longer than that, and the note if the backend refused them so. */
export const OTHER_TOO_LONG = 'At most 20,000 characters.';
/** The note when the backend refused the words as blank. */
export const OTHER_EMPTY = 'Type an answer to send it.';

/**
 * Whether `text` is blank: nothing but white space, as `\s` with U+0085 added. The backend and
 * the helper refuse blank words by the same rule (`nakama_schema::request::is_blank`), so the
 * field never sends what they refuse.
 */
export function isBlank(text: string): boolean {
  return /^[\s\u0085]*$/u.test(text);
}

/** Whether `text` can be sent as an answer in words: not blank, and within the cap. */
export function sendsWords(text: string): boolean {
  return !isBlank(text) && !tooLong(text);
}

/** Whether `text` is longer than {@link OTHER_MAX_CHARS}, counted as the backend counts. */
export function tooLong(text: string): boolean {
  return Array.from(text).length > OTHER_MAX_CHARS;
}

/**
 * Whether `wait`'s card offers "Other": Claude Code's own question, while its options can be
 * picked (only a held call's can).
 */
export function takesWords(wait: Pick<QuestionWait, 'origin'>, reply: QuestionReply): boolean {
  return wait.origin === 'ask_user_question' && picksOptions(reply);
}

/**
 * Whether `wait` can be answered from here: an `AskUserQuestion` call Nakama holds (`held`, Q84),
 * or by a message, the main agent's question that ends the turn, with options, in a session whose
 * process runs and that does not skip permission prompts. Nothing else is offered (FR-15, Q85).
 */
export function answerable(wait: QuestionWait, held: string | null = null): boolean {
  if (wait.options.length === 0) return false;
  if (wait.origin === 'ask_user_question') return held !== null;
  return wait.origin === 'end_of_turn' && wait.agentId === null && wait.live && !wait.skipsPrompts;
}

/** A question answered from Nakama, in any window, as the backend reports it. */
export interface AnsweredWait {
  readonly session: SessionKey;
  /** When the wait began, in epoch microseconds. */
  readonly since: number;
  readonly option: string;
}

/** The option sent from Nakama to `wait`, in any window; null when none was. */
export function sentTo(wait: QuestionWait, answered: readonly AnsweredWait[]): string | null {
  const found = answered.find(
    (answer) =>
      answer.session.source === wait.key.source &&
      answer.session.id === wait.key.id &&
      answer.since === wait.sinceUs,
  );
  return found?.option ?? null;
}

/**
 * How `wait`'s card can be answered, given what was done for it here (`answered`), the held
 * `AskUserQuestion` request of the wait, if any (`held`), and what was sent to it from any window
 * (`sent`, which wins).
 */
export function questionReplyOf(
  wait: QuestionWait,
  answered?: Answered,
  held: string | null = null,
  sent: string | null = null,
): QuestionReply {
  if (sent !== null) return { state: 'sent', option: sent };
  if (answered) return answered;
  if (!answerable(wait, held)) return { state: 'session' };
  return { state: 'options', held: wait.origin === 'ask_user_question' ? held : null };
}

/**
 * An `answer_held_question` rejection as an {@link AnswerFailure}: a request no longer pending was
 * answered in the session or moved on.
 */
export function heldAnswerFailureOf(cause: unknown): AnswerFailure {
  if (typeof cause !== 'object' || cause === null || !('kind' in cause)) return 'failed';
  switch (cause.kind) {
    case 'not_pending':
      return 'not_asking';
    case 'empty':
      return 'empty';
    case 'too_long':
      return 'too_long';
    default:
      return 'failed';
  }
}

/** An `answer_question` rejection as an {@link AnswerFailure}. */
export function answerFailureOf(cause: unknown): AnswerFailure {
  const kinds: readonly AnswerFailure[] = [
    'unavailable',
    'not_asking',
    'not_live',
    'skips_prompts',
    'no_socket',
    'failed',
  ];
  if (typeof cause === 'object' && cause !== null && 'kind' in cause) {
    const known = kinds.find((kind) => kind === cause.kind);
    if (known) return known;
  }
  return 'failed';
}

/** Whether the options can be picked (`sending`: shown, but waiting). */
export function picksOptions(reply: QuestionReply): boolean {
  return (
    reply.state === 'options' ||
    reply.state === 'sending' ||
    (reply.state === 'failed' &&
      (reply.failure === 'failed' ||
        reply.failure === 'unavailable' ||
        reply.failure === 'empty' ||
        reply.failure === 'too_long'))
  );
}

/** The note under a question's options, for its reply. */
export function questionNote(reply: QuestionReply, launcher: string | null): string {
  switch (reply.state) {
    case 'options':
    case 'sending':
      return (reply.held ?? null) === null ? SENDS_A_MESSAGE : ALSO_ASKING;
    case 'sent':
      return SENT;
    case 'failed':
      if (reply.failure === 'not_asking') return ANSWERED_IN_SESSION;
      if (reply.failure === 'empty') return OTHER_EMPTY;
      if (reply.failure === 'too_long') return OTHER_TOO_LONG;
      if (
        reply.failure === 'not_live' ||
        reply.failure === 'skips_prompts' ||
        reply.failure === 'no_socket'
      ) {
        return CANNOT_MESSAGE;
      }
      return sendFailedText(launcher);
    case 'session':
    default:
      return ANSWER_IN_SESSION;
  }
}
