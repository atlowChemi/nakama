import {
  computed,
  type ComputedRef,
  nextTick,
  type Ref,
  ref,
  useId,
  useTemplateRef,
  watch,
} from 'vue';

import { waitKey } from './permissions';
import {
  isBlank,
  type QuestionReply,
  type QuestionWait,
  sendsWords,
  takesWords,
  tooLong,
} from './questions';

/** The card a question's "Other" field belongs to: its wait, when it is a question. */
export interface OtherCard {
  /** The card's wait, for any kind: a new wait of the card starts afresh. */
  readonly wait: () => { readonly id: string; readonly sinceUs: number };
  /** The card's question, or null when the card is not one. */
  readonly question: () => Pick<QuestionWait, 'origin'> | null;
  /** How the question can be answered from here. */
  readonly reply: () => QuestionReply;
  /** Whether the options do nothing right now. */
  readonly inert: () => boolean;
  /** Sends the words, once they can be sent. */
  readonly send: (text: string) => void;
}

export interface OtherAnswer {
  readonly otherOpen: Ref<boolean>;
  readonly otherText: Ref<string>;
  /** The field's form, which the "Other" button controls. */
  readonly otherId: string;
  /** The too-long note under the field. */
  readonly otherLimitId: string;
  /** The hint that Send needs words, while the field is blank. */
  readonly otherEmptyId: string;
  /** Whether the field is blank, so Send says what it needs. */
  readonly otherBlank: ComputedRef<boolean>;
  /** Whether the card shows "Other". */
  readonly offersOther: ComputedRef<boolean>;
  readonly otherTooLong: ComputedRef<boolean>;
  /** Send does nothing: the options cannot be used, or the words are blank or too long. */
  readonly wordsInert: ComputedRef<boolean>;
  readonly onOther: () => Promise<void>;
  readonly onSendWords: () => void;
  readonly onWordsKeydown: (event: KeyboardEvent) => void;
}

/**
 * "Other" (Q84, the user's decision): Claude Code's own question Nakama holds also takes the
 * user's own words, as the session's picker offers. The button opens a field; once an answer is
 * on its way or sent, both stay, inert, so focus is not lost. Home's card and the conversation's
 * card share it. The card's template names the field `wordsField` and the button `otherButton`.
 * Call it in a component's setup.
 */
export function useOtherAnswer(card: OtherCard): OtherAnswer {
  const otherOpen = ref(false);
  const otherText = ref('');
  const otherId = useId();
  const otherLimitId = useId();
  const otherEmptyId = useId();
  const wordsField = useTemplateRef<HTMLTextAreaElement>('wordsField');
  const otherButton = useTemplateRef<HTMLButtonElement>('otherButton');
  const offersOther = computed(() => {
    const question = card.question();
    if (question?.origin !== 'ask_user_question') return false;
    const reply = card.reply();
    return otherOpen.value || takesWords(question, reply) || reply.state === 'sent';
  });
  const otherTooLong = computed(() => tooLong(otherText.value));
  const otherBlank = computed(() => isBlank(otherText.value));
  const wordsInert = computed(() => card.inert() || !sendsWords(otherText.value));

  // The card stays when the same agent asks again (its id is the session's and agent's), so the
  // field closes and forgets its words for each new wait: they answered the last question, not
  // this one. Focus in the field moves to the "Other" button, so it is not lost.
  watch(
    () => waitKey(card.wait()),
    async () => {
      const hadFocus = wordsField.value !== null && document.activeElement === wordsField.value;
      otherOpen.value = false;
      otherText.value = '';
      if (!hadFocus) return;
      await nextTick();
      otherButton.value?.focus();
    },
  );

  async function onOther(): Promise<void> {
    if (card.inert()) return;
    otherOpen.value = !otherOpen.value;
    if (!otherOpen.value) return;
    await nextTick();
    wordsField.value?.focus();
  }

  function onSendWords(): void {
    if (!wordsInert.value) card.send(otherText.value);
  }

  /** Enter sends, as in the composer; Shift+Enter starts a new line. */
  function onWordsKeydown(event: KeyboardEvent): void {
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    onSendWords();
  }

  return {
    otherOpen,
    otherText,
    otherId,
    otherLimitId,
    otherEmptyId,
    otherBlank,
    offersOther,
    otherTooLong,
    wordsInert,
    onOther,
    onSendWords,
    onWordsKeydown,
  };
}
