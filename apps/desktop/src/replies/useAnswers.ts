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
  sendsWords,
  sentTo,
} from './questions';

/** How many waits' answers are remembered; the oldest go first. */
const MAX_ANSWERED = 64;

export interface Answers {
  /** How `wait`'s card can be answered right now. Reactive. */
  readonly replyOf: (wait: QuestionWait) => QuestionReply;
  /** Sends `option` to `wait`'s session; never rejects (a failure shows on the card). */
  readonly answer: (wait: QuestionWait, option: string) => Promise<void>;
  /**
   * Answers `wait`'s held `AskUserQuestion` with the user's own words ("Other"), as typed;
   * nothing for any other question, or for blank or too long words. Never rejects.
   */
  readonly answerInWords: (wait: QuestionWait, text: string) => Promise<void>;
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

  /** Whether `wait` takes a new answer: none on its way or sent, here or from any window. */
  function open(wait: QuestionWait): boolean {
    const current = answered.value.get(waitKey(wait));
    if (current?.state === 'sending' || current?.state === 'sent') return false;
    return sentTo(wait, sent.value) === null;
  }

  /** Sends `option` (a label, or words) for `wait` with `post`, and records how it went. */
  async function send(
    wait: QuestionWait,
    option: string,
    held: string | null,
    post: () => Promise<unknown>,
  ): Promise<void> {
    const key = waitKey(wait);
    record(key, { state: 'sending', option, held });
    try {
      await post();
      record(key, { state: 'sent', option });
    } catch (cause: unknown) {
      const failure = held === null ? answerFailureOf(cause) : heldAnswerFailureOf(cause);
      record(key, { state: 'failed', failure });
    }
  }

  async function answer(wait: QuestionWait, option: string): Promise<void> {
    if (!open(wait)) return;
    const held = heldOf(wait);
    if (!answerable(wait, held) || !wait.options.some((offered) => offered.label === option)) {
      return;
    }
    await send(wait, option, held, () =>
      held === null
        ? commands.answerQuestion(wait.key, wait.sinceUs, option)
        : commands.answerHeldQuestion(held, wait.sinceUs, option),
    );
  }

  async function answerInWords(wait: QuestionWait, text: string): Promise<void> {
    if (!open(wait)) return;
    const held = heldOf(wait);
    if (held === null || !answerable(wait, held) || !sendsWords(text)) return;
    await send(wait, text, held, () =>
      commands.answerHeldQuestionInWords(held, wait.sinceUs, text),
    );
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
    answerInWords,
  };
}
