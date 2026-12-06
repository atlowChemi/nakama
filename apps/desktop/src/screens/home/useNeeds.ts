import { useNow } from '@nakama/ui/time/useNow';
import { computed, nextTick, type Ref, ref, shallowRef, watch } from 'vue';

import type { PermissionChoice } from '../../bindings';
import { decidableId, type PermissionReply } from '../../replies/permissions';
import type { QuestionReply } from '../../replies/questions';
import { useAnswers } from '../../replies/useAnswers';
import { usePermissions } from '../../replies/usePermissions';
import { cardFocus, keepCardFocus, restoreCardFocus } from '../cardFocus';
import { type Need, type NeedItem, needsOf, holdNeeds } from './needs';
import { type Hold, useHold } from './useExpiryHold';
import { useHomeSessions } from './useHomeSessions';
import { useHomeDir } from './useProjects';

/** The cards' ids, in order. */
function ids(list: readonly NeedItem[]): string[] {
  return list.map((item) => item.need.id);
}

export interface Needs {
  /** The cards shown, oldest first, with those answered while the hold was on kept in place. */
  readonly items: Readonly<Ref<readonly NeedItem[]>>;
  /** Bind on the section: see {@link useHold}. */
  readonly hold: Pick<Hold, 'onPointer' | 'onFocus'>;
  /** How a permission card can be answered (RPL-2); reactive. */
  readonly replyOf: (need: Need) => PermissionReply;
  /** Answers a permission card Nakama holds with Allow once or Deny. */
  readonly decide: (need: Need, choice: PermissionChoice) => void;
  /** How a question card can be answered (RPL-5); reactive. */
  readonly answerOf: (need: Need) => QuestionReply;
  /** Sends a question card's option to its session. */
  readonly answer: (need: Need, option: string) => void;
  /** Answers a held `AskUserQuestion` card in the user's own words ("Other"). */
  readonly answerInWords: (need: Need, text: string) => void;
}

/**
 * The Needs you cards, kept live from `sessions_changed` through the sessions Home shares
 * ({@link useHomeSessions}): a card appears when a session starts waiting and leaves when the
 * wait is answered.
 *
 * So cards do not move under the user (PRD 07 FR-8), while the pointer or focus is in `section`
 * ({@link useHold}) an answered card stays in its place, marked answered, and new cards join at
 * the end; once the hold ends, the cards are put in order. When a change drops keyboard focus
 * ({@link restoreCardFocus}), it moves to the same card if it stayed (its wait changed kind), else
 * to the card now in its place, else to the one before, else to the section's `heading`, also when
 * only a card's controls change (its reply). Call it in a component's setup.
 */
export function useNeeds(
  section: Readonly<Ref<HTMLElement | null>> = ref(null),
  heading: Readonly<Ref<HTMLElement | null>> = ref(null),
): Needs {
  const { sessions } = useHomeSessions();
  const home = useHomeDir();
  const now = useNow();
  const { held, onPointer, onFocus } = useHold(section, now);
  const live = computed<readonly Need[]>(() => needsOf(sessions.value, { home: home.value }));
  const items = shallowRef<readonly NeedItem[]>(holdNeeds([], live.value, false));

  function cards(): Element[] {
    return [...(section.value?.querySelectorAll('[data-test="need"]') ?? [])];
  }

  async function update(): Promise<void> {
    const before = cardFocus(section.value, cards(), ids(items.value));
    items.value = holdNeeds(items.value, live.value, held.value);
    if (!before.inside) return;
    // A card that left, or whose kind changed under focus, dropped focus to the page.
    await nextTick();
    restoreCardFocus(before, cards(), ids(items.value), () => heading.value);
  }

  watch([live, held], () => void update());

  const permissions = usePermissions();
  function decide(need: Need, choice: PermissionChoice): void {
    const id = need.kind === 'permission' ? decidableId(permissions.replyOf(need)) : null;
    if (id !== null) void permissions.decide(need, id, choice);
  }
  const answers = useAnswers(permissions.pending);
  function answerOf(need: Need): QuestionReply {
    return need.kind === 'question' ? answers.replyOf(need) : { state: 'session' };
  }
  function answer(need: Need, option: string): void {
    if (need.kind === 'question') void answers.answer(need, option);
  }
  function answerInWords(need: Need, text: string): void {
    if (need.kind === 'question') void answers.answerInWords(need, text);
  }
  // A card's controls follow its reply, which can change before the session does (the held
  // request answered in the session takes Allow and Deny away): focus is kept across that too.
  keepCardFocus(
    () =>
      JSON.stringify(
        items.value.map(({ need }) => [
          need.id,
          need.kind === 'permission' ? permissions.replyOf(need) : null,
          answerOf(need),
        ]),
      ),
    {
      container: () => section.value,
      cards,
      ids: () => ids(items.value),
      fallback: () => heading.value,
    },
  );
  return {
    items,
    hold: { onPointer, onFocus },
    replyOf: permissions.replyOf,
    decide,
    answerOf,
    answer,
    answerInWords,
  };
}
