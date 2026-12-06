import { nextTick, watch, type WatchSource } from 'vue';

/**
 * Keeping keyboard focus while cards come and go (PRD 07 FR-8), for Home's Needs you and the
 * conversation's waits. Removing the element with focus drops focus to the page: a card that
 * went, a card whose kind changed (its controls are others), or a container that went with its
 * last card. Read where focus was with {@link cardFocus} before the cards change, and put it back
 * with {@link restoreCardFocus} once they rendered; {@link keepCardFocus} does both for a change
 * of the cards' controls alone.
 */

/** Where focus was among the cards, read before they change. */
export interface CardFocus {
  /** Whether focus was in the container: on a card, or on the container itself. */
  readonly inside: boolean;
  /** The focused card's index; -1 when focus was on none. */
  readonly index: number;
  /** The focused card's id; null when focus was on none. */
  readonly id: string | null;
}

/** Where focus is among `cards` of `container`, whose ids are `ids` in the same order. */
export function cardFocus(
  container: Element | null,
  cards: readonly Element[],
  ids: readonly string[],
): CardFocus {
  const focused = document.activeElement;
  if (focused === null || container === null || !container.contains(focused)) {
    return { inside: false, index: -1, id: null };
  }
  const index = cards.findIndex((card) => card.contains(focused));
  return { inside: true, index, id: index === -1 ? null : (ids[index] ?? null) };
}

/** Whether focus was dropped to the page. */
function dropped(): boolean {
  const focused = document.activeElement;
  return focused === null || focused === document.body || !focused.isConnected;
}

/**
 * Where focus goes in `card`: its first control, else the card itself, which then takes focus
 * from script only (`tabindex="-1"`): a card Nakama cannot answer has no control.
 */
export function focusTarget(card: Element | undefined): HTMLElement | null {
  const control = card?.querySelector<HTMLElement>('a[href], button');
  if (control) return control;
  if (!(card instanceof HTMLElement)) return null;
  if (!card.hasAttribute('tabindex')) {
    card.tabIndex = -1;
    // Only while it has focus: the card is the template's, which sets no tabindex.
    card.addEventListener(
      'blur',
      () => {
        card.removeAttribute('tabindex');
      },
      { once: true },
    );
  }
  return card;
}

/**
 * Once the cards changed and rendered: when focus was among them (`before`) and the change
 * dropped it, puts it on the same card if it stayed (the control with focus went), else on the
 * card now in its place, else the one before, else on `fallback`. Focus that stayed, or was
 * elsewhere, is left alone.
 */
export function restoreCardFocus(
  before: CardFocus,
  cards: readonly Element[],
  ids: readonly string[],
  fallback: () => HTMLElement | null,
): void {
  if (!before.inside || !dropped()) return;
  const same = before.id === null ? -1 : ids.indexOf(before.id);
  let at = same;
  if (at === -1 && before.index !== -1) at = Math.min(before.index, cards.length - 1);
  (focusTarget(cards[at]) ?? fallback())?.focus();
}

/** Where the cards are, for {@link keepCardFocus}. */
export interface Cards {
  /** The element that holds the cards; null while it is not shown. */
  readonly container: () => Element | null;
  /** The cards, in order. */
  readonly cards: () => Element[];
  /** The cards' ids, in the same order. */
  readonly ids: () => readonly string[];
  /** Where focus goes when no card is left to take it. */
  readonly fallback: () => HTMLElement | null;
}

/**
 * Keeps focus among `cards` when `controls` changes: what the cards' controls show, which can
 * change while the cards stay (Allow and Deny go when the held request is answered in the session
 * before the session reports it). Call it in a component's setup.
 */
export function keepCardFocus(controls: WatchSource<string>, cards: Cards): void {
  watch(controls, async () => {
    const before = cardFocus(cards.container(), cards.cards(), cards.ids());
    if (!before.inside) return;
    await nextTick();
    restoreCardFocus(before, cards.cards(), cards.ids(), cards.fallback);
  });
}
