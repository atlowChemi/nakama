import { shallowRef } from 'vue';

import { type AnsweredQuestion, commands, events } from '../bindings';
import { listenInScopeReady } from '../installer/connection';
import { waitKey } from './permissions';
import {
  type Answered,
  answerable,
  answerFailureOf,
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
 * live from `questions_answered` (it listens before it lists, so no change is lost). What was
 * sent is remembered for its wait, so a card the hold keeps in place still says so; a newer wait
 * of the same card starts afresh. One option at a time: a second pick while one is on its way,
 * or after one was sent, does nothing, and the backend answers each wait once whichever window
 * asks. Call it in a component's setup.
 */
export function useAnswers(): Answers {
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
    if (!answerable(wait) || !wait.options.some((offered) => offered.label === option)) return;
    record(key, { state: 'sending', option });
    try {
      await commands.answerQuestion(wait.key, option);
      record(key, { state: 'sent', option });
    } catch (cause: unknown) {
      record(key, { state: 'failed', failure: answerFailureOf(cause) });
    }
  }

  return {
    replyOf: (wait) =>
      questionReplyOf(wait, answered.value.get(waitKey(wait)), sentTo(wait, sent.value)),
    answer,
  };
}
