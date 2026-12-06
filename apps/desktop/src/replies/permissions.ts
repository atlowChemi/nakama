import type {
  DecidedPermission,
  DecideError,
  PendingPermission,
  PermissionChoice,
  SessionKey,
} from '../bindings';

/**
 * Permission decisions from Nakama (RPL-2, PRD 09 FR-1 to FR-6): which permission cards can be
 * answered here, and what each says. Pure functions, so the components only render.
 *
 * The hook helper holds a permission request until the user answers it here or in the session
 * (RPL-1, Q82). While it does, the request is a {@link PendingPermission}, and the card offers
 * Allow once and Deny. The session asks in its own window at the same time, so the card says so
 * and shows no remaining time (FR-4). Answered either way, the backend closes the wait at once
 * (FR-5, AC-7). The backend remembers the last requests decided here and sends them with the
 * pending ones, so every window's card says what was chosen.
 */

/** A card's wait, as {@link replyOf} matches it to a held request. */
export interface PermissionWait {
  /** The card's id: its session and agent ({@link waitKey}). */
  readonly id: string;
  readonly key: SessionKey;
  /** The sub-agent that waits; null for the main agent. */
  readonly agentId: string | null;
  /** When the wait began, in epoch microseconds. */
  readonly sinceUs: number;
}

/** Why a decision could not be sent. */
export type DecideFailure = 'not_pending' | 'failed';

/**
 * How a permission card can be answered:
 * - `held`: Nakama holds the request; Allow once and Deny answer it (`id` for `decide_permission`);
 * - `sending`: a choice is on its way;
 * - `decided`: answered here, until the session moves on;
 * - `failed`: the answer did not go through. `not_pending` when it was already answered in the
 *   session (the card resolves with the session's next change); otherwise it can be tried again;
 * - `session`: Nakama does not hold it (it started after the request, the session is ignored, or
 *   its tool cannot be answered from Nakama): answer in the session.
 */
export type PermissionReply =
  | { readonly state: 'held'; readonly id: string }
  | { readonly state: 'sending'; readonly id: string; readonly choice: PermissionChoice }
  | { readonly state: 'decided'; readonly choice: PermissionChoice }
  | { readonly state: 'failed'; readonly id: string; readonly failure: DecideFailure }
  | { readonly state: 'session' };

/** The labels of a permission's buttons, in order: the first is the primary one. */
export const DECISIONS: readonly { readonly choice: PermissionChoice; readonly label: string }[] = [
  { choice: 'allow', label: 'Allow once' },
  { choice: 'deny', label: 'Deny' },
];

/** What a card says once decided here. */
export const DECIDED_LABEL: Readonly<Record<PermissionChoice, string>> = {
  allow: 'Allowed',
  deny: 'Denied',
};

/** The note while Nakama holds the request: the session asks too (RPL-P1, FR-4). */
export const ALSO_ASKING = 'Also asking in the session';

/** The note once decided here. */
export const SENT = 'Sent to the session.';

/** The note when the session answered first. */
export const ANSWERED_IN_SESSION = 'Already answered in the session.';

/** The note when sending failed: where to answer instead. */
export function sendFailedText(launcher: string | null): string {
  return `Could not send your answer. Try again, or answer in ${launcher ?? 'the session'}.`;
}

/** The note when Nakama does not hold the request. */
export function answerInSessionText(launcher: string | null): string {
  return `Answer in ${launcher ?? 'the session'}. Nakama is not holding this request.`;
}

/** One string for a wait: its card and when it began, so a newer wait of the card is another. */
export function waitKey(wait: Pick<PermissionWait, 'id' | 'sinceUs'>): string {
  return `${wait.id}@${wait.sinceUs}`;
}

function sameKey(a: SessionKey, b: SessionKey): boolean {
  return a.source === b.source && a.id === b.id;
}

/** Claude Code's question tool, whose request Nakama holds as a question (Q84). */
export const ASK_USER_QUESTION = 'AskUserQuestion';

/** The wait of a card, as matching a held request needs it. */
type WaitOf = Pick<PermissionWait, 'key' | 'agentId' | 'sinceUs'>;

/**
 * Of `items`, the newest whose request is `wait`'s: see {@link heldFor}. A permission's wait takes
 * only permissions; a `question`'s, only held `AskUserQuestion` calls (Q84).
 */
function newestFor<T>(
  wait: WaitOf,
  items: readonly T[],
  requestOf: (item: T) => PendingPermission,
  question: boolean,
): T | null {
  let found: T | null = null;
  for (const item of items) {
    const request = requestOf(item);
    if (
      (request.tool_name === ASK_USER_QUESTION) === question &&
      sameKey(request.session, wait.key) &&
      (request.agent_id ?? null) === wait.agentId &&
      request.wait === wait.sinceUs &&
      (found === null || request.asked > requestOf(found).asked)
    ) {
      found = item;
    }
  }
  return found;
}

/**
 * The held request of `wait`: of its session and agent, the one held for this very wait (its
 * `wait` is when this wait began), so a card left over from an older wait never offers, or
 * answers, the agent's next request. Null when none is held. A permission's wait takes only
 * permissions; a `question`'s, only held `AskUserQuestion` calls (Q84).
 */
export function heldFor(
  wait: WaitOf,
  pending: readonly PendingPermission[],
  question = false,
): PendingPermission | null {
  return newestFor(wait, pending, (request) => request, question);
}

/** The permission of `wait` decided in Nakama, matched as {@link heldFor} does; null when none. */
export function decidedFor(
  wait: WaitOf,
  decided: readonly DecidedPermission[],
): DecidedPermission | null {
  return newestFor(wait, decided, (entry) => entry.request, false);
}

/** Choices on their way and failures, by the held request's id. */
export interface Attempts {
  readonly sending: ReadonlyMap<string, PermissionChoice>;
  readonly failed: ReadonlyMap<string, DecideFailure>;
  /** The wait each attempt was for ({@link waitKey}), to say why after it ended. */
  readonly waits: ReadonlyMap<string, string>;
}

export const NO_ATTEMPTS: Attempts = { sending: new Map(), failed: new Map(), waits: new Map() };

/**
 * How `wait`'s card can be answered (see {@link PermissionReply}). `decided` are the requests
 * decided in Nakama: a decision shows until a newer request of the wait is held.
 */
export function replyOf(
  wait: PermissionWait,
  pending: readonly PendingPermission[],
  decided: readonly DecidedPermission[],
  attempts: Attempts = NO_ATTEMPTS,
): PermissionReply {
  const key = waitKey(wait);
  const held = heldFor(wait, pending);
  const done = decidedFor(wait, decided);
  if (done && (held === null || done.request.asked >= held.asked)) {
    return { state: 'decided', choice: done.choice };
  }
  if (held === null) {
    // Sent, then the session moved on before the answer was in: say so rather than "not held".
    for (const [id, failure] of attempts.failed) {
      if (failure === 'not_pending' && attempts.waits.get(id) === key) {
        return { state: 'failed', id, failure };
      }
    }
    return { state: 'session' };
  }
  const choice = attempts.sending.get(held.id);
  if (choice) return { state: 'sending', id: held.id, choice };
  const failure = attempts.failed.get(held.id);
  if (failure) return { state: 'failed', id: held.id, failure };
  return { state: 'held', id: held.id };
}

/** A `decide_permission` rejection as a {@link DecideFailure}. */
export function failureOf(cause: unknown): DecideFailure {
  const notPending: DecideError['kind'] = 'not_pending';
  return typeof cause === 'object' && cause !== null && 'kind' in cause && cause.kind === notPending
    ? 'not_pending'
    : 'failed';
}

/** The note under a permission's buttons, for its reply. */
export function replyNote(reply: PermissionReply, launcher: string | null): string {
  switch (reply.state) {
    case 'held':
    case 'sending':
      return ALSO_ASKING;
    case 'decided':
      return SENT;
    case 'failed':
      return reply.failure === 'not_pending' ? ANSWERED_IN_SESSION : sendFailedText(launcher);
    case 'session':
    default:
      return answerInSessionText(launcher);
  }
}

/** Whether the card shows Allow once and Deny. */
export function showsDecisions(reply: PermissionReply): boolean {
  return (
    reply.state === 'held' ||
    reply.state === 'sending' ||
    (reply.state === 'failed' && reply.failure === 'failed')
  );
}

/**
 * Whether the card keeps Allow once and Deny: while they can answer, and once a choice was made
 * or came too late, when they stay, inert ({@link decidableId} is null), so focus on one is not
 * lost.
 */
export function keepsDecisions(reply: PermissionReply): boolean {
  return showsDecisions(reply) || reply.state === 'decided' || reply.state === 'failed';
}

/** The held request a choice on this reply would answer; null when nothing can be sent now. */
export function decidableId(reply: PermissionReply): string | null {
  if (reply.state === 'held') return reply.id;
  if (reply.state === 'failed' && reply.failure === 'failed') return reply.id;
  return null;
}
