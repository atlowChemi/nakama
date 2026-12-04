import { useNow } from '@nakama/ui/time/useNow';
import { computed, nextTick, type Ref, ref, shallowRef, watch } from 'vue';

import type { PermissionChoice } from '../../bindings';
import { decidableId, type PermissionReply } from '../../replies/permissions';
import type { QuestionReply } from '../../replies/questions';
import { useAnswers } from '../../replies/useAnswers';
import { usePermissions } from '../../replies/usePermissions';
import { type Need, type NeedItem, needsOf, holdNeeds } from './needs';
import { type Hold, useHold } from './useExpiryHold';
import { useHomeSessions } from './useHomeSessions';
import { useHomeDir } from './useProjects';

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

/** The first control in `element`, to give focus to. */
function firstControl(element: Element | undefined): HTMLElement | null {
  return element?.querySelector<HTMLElement>('a[href], button') ?? null;
}

/**
 * The Needs you cards, kept live from `sessions_changed` through the sessions Home shares
 * ({@link useHomeSessions}): a card appears when a session starts waiting and leaves when the
 * wait is answered.
 *
 * So cards do not move under the user (PRD 07 FR-8), while the pointer or focus is in `section`
 * ({@link useHold}) an answered card stays in its place, marked answered, and new cards join at
 * the end; once the hold ends, the cards are put in order. When a card with keyboard focus leaves,
 * focus moves to the card now in its place, else to the one before, else to the section's
 * `heading`. Call it in a component's setup.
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

  /** The index of the card that has focus, if one does. */
  function focusedIndex(): number {
    const focused = document.activeElement;
    const cards = section.value?.querySelectorAll('[data-test="need"]') ?? [];
    return [...cards].findIndex((card) => focused !== null && card.contains(focused));
  }

  async function update(): Promise<void> {
    const before = items.value;
    const focused = focusedIndex();
    const focusedId = focused === -1 ? null : before[focused]?.need.id;
    items.value = holdNeeds(before, live.value, held.value);
    if (focusedId === null || focusedId === undefined) return;
    if (items.value.some((item) => item.need.id === focusedId)) return;
    // The focused card left: removing it dropped focus to the page.
    await nextTick();
    const cards = section.value?.querySelectorAll('[data-test="need"]') ?? [];
    const next = cards[Math.min(focused, cards.length - 1)];
    (firstControl(next) ?? heading.value)?.focus();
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
