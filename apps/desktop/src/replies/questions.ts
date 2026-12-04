import type { AnswerError, QuestionOrigin, SessionKey } from '../bindings';
import { ANSWERED_IN_SESSION, SENT, sendFailedText } from './permissions';

/**
 * Answering a question from Nakama (RPL-5, PRD 09 FR-14 and FR-15). A question that ends the turn
 * is answered by the user's next message, so its options are buttons that send the picked one to
 * the session as a message (`answer_question`). Claude Code's own questions (`AskUserQuestion`)
 * and MCP forms are not answered by a message: their options show with "Answer in the session",
 * and Open conversation. Pure functions, so the components only render.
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
export type AnswerFailure = AnswerError['kind'];

/**
 * How a question card can be answered:
 * - `options`: its options send the picked one to the session;
 * - `sending`: `option` is on its way, and the buttons wait;
 * - `sent`: `option` was sent, and the buttons are gone, for this wait only;
 * - `failed`: nothing was sent; the buttons stay to try again only when `failure` is `failed`;
 * - `session`: answer in the session (FR-15): its options show, but do nothing.
 */
export type QuestionReply =
  | { readonly state: 'options' }
  | { readonly state: 'sending'; readonly option: string }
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

/** What a question card shows once an option was sent: "Sent “Commit”". */
export function sentLabel(option: string): string {
  return `Sent “${option}”`;
}

/**
 * Whether a message answers `wait`: the main agent's question that ends the turn, with options, in
 * a session whose process runs and that does not skip permission prompts. Nothing else is offered
 * (FR-15, Q85).
 */
export function answerable(wait: QuestionWait): boolean {
  return (
    wait.origin === 'end_of_turn' &&
    wait.agentId === null &&
    wait.live &&
    !wait.skipsPrompts &&
    wait.options.length > 0
  );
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
 * How `wait`'s card can be answered, given what this window did for it (`answered`) and what was
 * sent to it from any window (`sent`, which wins).
 */
export function questionReplyOf(
  wait: QuestionWait,
  answered?: Answered,
  sent: string | null = null,
): QuestionReply {
  if (sent !== null) return { state: 'sent', option: sent };
  if (answered) return answered;
  return answerable(wait) ? { state: 'options' } : { state: 'session' };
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
    (reply.state === 'failed' && (reply.failure === 'failed' || reply.failure === 'unavailable'))
  );
}

/** The note under a question's options, for its reply. */
export function questionNote(reply: QuestionReply, launcher: string | null): string {
  switch (reply.state) {
    case 'options':
    case 'sending':
      return SENDS_A_MESSAGE;
    case 'sent':
      return SENT;
    case 'failed':
      if (reply.failure === 'not_asking') return ANSWERED_IN_SESSION;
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
