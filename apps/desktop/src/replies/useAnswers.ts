import { type Ref, ref, shallowRef } from 'vue';

import { type AnsweredQuestion, commands, events, type PendingPermission } from '../bindings';
import { listenInScopeReady } from '../installer/connection';
import { heldFor, waitKey } from './permissions';
import {
  type Answered,
  answerable,
  answerFailureOf,
  heldAnswerFailureOf,
  type QuestionReply,
  questionReplyOf,
  type QuestionWait,
  sentTo,
} from './questions';

/** How many waits' answers are remembered; the oldest go first. */
const MAX_ANSWERED = 64;

export interface Answers {
  /** How `wait`'s card can be answered right now. Reactive. */
  readonly replyOf: (wait: QuestionWait) => QuestionReply;
  /** Sends `option` to `wait`'s session; never rejects (a failure shows on the card). */
  readonly answer: (wait: QuestionWait, option: string) => Promise<void>;
}

/**
 * Answers to questions (RPL-5): what this window sent or tried, and what any window sent, kept
 * live from `questions_answered` (it listens before it lists, so no change is lost). An
 * `AskUserQuestion` call Nakama holds (`pending`, Q84) is answered through its hook; an
 * end-of-turn question, by a message. What was sent is remembered for its wait, so a card the
 * hold keeps in place still says so; a newer wait of the same card starts afresh. One option at
 * a time: a second pick while one is on its way, or after one was sent, does nothing, and the
 * backend answers each wait once whichever window asks. Call it in a component's setup.
 */
export function useAnswers(
  pending: Readonly<Ref<readonly PendingPermission[]>> = ref([]),
): Answers {
  const answered = shallowRef<ReadonlyMap<string, Answered>>(new Map());
  const sent = shallowRef<readonly AnsweredQuestion[]>([]);
  let changed = false;

  void (async () => {
    await listenInScopeReady(() =>
      events.questionsAnswered.listen((event) => {
        changed = true;
        sent.value = event.payload.answered;
      }),
    );
    try {
      const listed = await commands.listAnsweredQuestions();
      if (!changed && Array.isArray(listed)) sent.value = listed;
    } catch {
      // No backend: nothing was sent.
    }
  })();

  /** The held `AskUserQuestion` request of `wait`, if Nakama holds one. */
  function heldOf(wait: QuestionWait): string | null {
    if (wait.origin !== 'ask_user_question') return null;
    return heldFor(wait, pending.value, true)?.id ?? null;
  }

  function record(key: string, value: Answered): void {
    const next = new Map(answered.value);
    next.delete(key);
    next.set(key, value);
    for (const old of next.keys()) {
      if (next.size <= MAX_ANSWERED) break;
      next.delete(old);
    }
    answered.value = next;
  }

  async function answer(wait: QuestionWait, option: string): Promise<void> {
    const key = waitKey(wait);
    const current = answered.value.get(key);
    if (current?.state === 'sending' || current?.state === 'sent') return;
    if (sentTo(wait, sent.value) !== null) return;
    const held = heldOf(wait);
    if (!answerable(wait, held) || !wait.options.some((offered) => offered.label === option)) {
      return;
    }
    record(key, { state: 'sending', option, held });
    try {
      if (held === null) await commands.answerQuestion(wait.key, option);
      else await commands.answerHeldQuestion(held, option);
      record(key, { state: 'sent', option });
    } catch (cause: unknown) {
      const failure = held === null ? answerFailureOf(cause) : heldAnswerFailureOf(cause);
      record(key, { state: 'failed', failure });
    }
  }

  return {
    replyOf: (wait) =>
      questionReplyOf(
        wait,
        answered.value.get(waitKey(wait)),
        heldOf(wait),
        sentTo(wait, sent.value),
      ),
    answer,
  };
}
