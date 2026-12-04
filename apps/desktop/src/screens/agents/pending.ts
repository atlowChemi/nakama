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
 * Whether the transcript's own card for a pending `AskUserQuestion` gives way to the card at the
 * end: the session's main agent waits on such a question, so the two would ask the same thing.
 * A sub-agent's question is in its own transcript, not this one.
 */
export function askedAtTheEnd(session: SessionSummary): boolean {
  return waitsOf(session).some((wait) => wait.agent_id === null && asksMidTurn(wait.request));
}

/**
 * Whether `item` is a question still waiting for its answer in the transcript, that the card at
 * the end asks in full. That card shows a call's first question only, as Home's does: a call that
 * asks several keeps its own card, so none of them goes unseen.
 */
export function isPendingQuestion(item: Item): boolean {
  return item.kind === 'question' && item.outcome.state === 'pending' && item.questions.length <= 1;
}

/** What a pending question in the transcript says while the card at the end asks it. */
export const ASKED_BELOW = 'Waiting for your answer: Claude is asking below.';
