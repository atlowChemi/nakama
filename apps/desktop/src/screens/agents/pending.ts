import type { Attention, AttentionRequest, Item, SessionSummary } from '../../bindings';
import { needOf, type PermissionNeed, type QuestionNeed, waitsOf } from '../home/needs';

/**
 * What the open session waits on you for, at the end of its conversation (PRD 08 FR-5, CNV-5):
 * one "Claude is asking" card per wait, oldest first, from the session's attention state (HKH-3),
 * so a card appears and goes with the attention events. Each says what Home's card for the wait
 * says. Pure functions, so the components only render. Every string from a session is agent
 * output: render it as text only.
 */

/**
 * Claude Code's `message` for a peer message a terminal session holds for approval (Q86, RPL-P2).
 * Until the held-message wait is a kind of its own (RPL-2), it arrives as a permission wait with
 * no tool and exactly this message.
 */
export const HELD_MESSAGE = 'A message from another session needs your approval';

/** What a held message's card says (Q86, PRD 09 FR-16): it is approved in the session. */
export const HELD_MESSAGE_ASK = 'A message from another session needs your approval in the session';

/** A peer message the session holds until the user approves it there (Q86): no actions. */
export interface HeldMessageAsk extends Omit<
  PermissionNeed,
  'kind' | 'ask' | 'summary' | 'message'
> {
  readonly kind: 'held_message';
}

/** One wait of the open session, as its card shows it. */
export type PendingAsk = PermissionNeed | QuestionNeed | HeldMessageAsk;

/** The card's label, as Home's cards say it. */
export const PENDING_KIND_LABEL: Readonly<Record<PendingAsk['kind'], string>> = {
  permission: 'Permission',
  question: 'Question',
  held_message: 'Held message',
};

/**
 * Whether `request` is the held-message reminder (Q86): its own kind once RPL-2 adds it, or, until
 * then, a permission wait with no tool and exactly {@link HELD_MESSAGE}.
 */
export function isHeldMessage(request: {
  readonly type: string;
  readonly tool_name?: string | null;
  readonly message?: string | null;
}): boolean {
  if (request.type === 'held_message') return true;
  return (
    request.type === 'permission' &&
    !request.tool_name?.trim() &&
    request.message?.trim() === HELD_MESSAGE
  );
}

/** One card for one wait of `session`. */
export function pendingOf(session: SessionSummary, wait: Attention): PendingAsk {
  const need = needOf(session, wait, null);
  if (!isHeldMessage(wait.request) || need.kind !== 'permission') return need;
  const { ask: _ask, summary: _summary, message: _message, ...base } = need;
  return { ...base, kind: 'held_message' };
}

/** Every wait of `session`, oldest first, as its card shows it; none unless it needs you. */
export function pendingAsks(session: SessionSummary): PendingAsk[] {
  return waitsOf(session)
    .map((wait) => pendingOf(session, wait))
    .toSorted((a, b) => a.sinceUs - b.sinceUs || a.id.localeCompare(b.id));
}

/**
 * Who asks, as the card's heading (PRD 08 FR-5): Claude, or one of its sub-agents; "The agent" for
 * an agent that is not Claude.
 */
export function askerText(ask: PendingAsk, session: Pick<SessionSummary, 'tool'>): string {
  if (ask.subAgent) return 'A sub-agent is asking';
  return session.tool?.kind === 'other_agent' ? 'The agent is asking' : 'Claude is asking';
}

/** Whether `request` is a question the agent's question tool asks mid-turn (`AskUserQuestion`). */
function asksMidTurn(request: AttentionRequest): boolean {
  return request.type === 'question' && request.origin === 'ask_user_question';
}

/**
 * Whether `item` is a question still waiting for its answer in the transcript, that the card at
 * the end asks in full. That card shows a call's first question only, as Home's does: a call that
 * asks several keeps its own card, so none of them goes unseen.
 */
function askedInFull(item: Item): boolean {
  return item.kind === 'question' && item.outcome.state === 'pending' && item.questions.length <= 1;
}

/**
 * The transcript items whose own card gives way to the card at the end, by id: each pending
 * `AskUserQuestion` the session's main agent waits on, so the two do not ask the same thing. A
 * wait names its call (`tool_use_id`) when the backend knows it, and only that call's item gives
 * way; a wait that names none takes the last pending question, the one a blocked turn waits on.
 * Older questions that never got a result keep their cards. A sub-agent's question is in its own
 * transcript, not this one.
 */
export function askedAtTheEnd(session: SessionSummary, items: readonly Item[]): Set<string> {
  const waits = waitsOf(session).filter(
    (wait) => wait.agent_id === null && asksMidTurn(wait.request),
  );
  const ids = new Set<string>();
  if (waits.length === 0) return ids;
  const calls = new Set(
    waits.map((wait) => wait.tool_use_id).filter((id): id is string => typeof id === 'string'),
  );
  const unnamed = waits.some((wait) => typeof wait.tool_use_id !== 'string');
  let lastPending = true;
  // From the end: the questions waited on are the newest.
  for (let at = items.length - 1; at >= 0; at -= 1) {
    const item = items[at];
    if (item?.kind !== 'question' || item.outcome.state !== 'pending') continue;
    const named = calls.delete(item.tool_use_id);
    if ((named || (unnamed && lastPending)) && askedInFull(item)) ids.add(item.id);
    lastPending = false;
    if (calls.size === 0 && !unnamed) break;
  }
  return ids;
}

/**
 * What a card's buttons say while they cannot be used yet: answering from Nakama comes with
 * replies (RPL-2b, RPL-5); until then the session's own app answers.
 */
export function answerInTheSessionText(launcher: string | null): string {
  return `Answer in ${launcher ?? 'the session'} for now. Answering from here comes in a later version.`;
}

/** What a pending question in the transcript says while the card at the end asks it. */
export const ASKED_BELOW = 'Waiting for your answer: Claude is asking below.';
