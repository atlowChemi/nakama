import { computed, nextTick, type Ref, type ShallowRef, shallowRef, watch } from 'vue';

import type { SessionSummary } from '../../bindings';
import { cardFocus, restoreCardFocus } from '../cardFocus';
import { type PendingAsk, pendingAsks } from './pending';

/** The cards' ids, in order. */
function ids(list: readonly PendingAsk[]): string[] {
  return list.map((ask) => ask.id);
}

/**
 * The cards for what `session` waits on (CNV-5), kept live from its attention events: a card
 * appears when the session starts waiting and goes when the wait is answered. Cards are looked up
 * in `section`, which takes focus itself. When focus in it is dropped, it moves as Home's Needs
 * you does (PRD 07 FR-8, {@link restoreCardFocus}): to the same card when only its controls
 * changed (its wait changed kind), else to the card now in its place, else the one before, else
 * to the section, else to `fallback` (the conversation), as when the section goes with its last
 * card. A card with no control takes focus itself. Call it in a component's setup.
 */
export function usePendingAsks(
  session: Readonly<Ref<SessionSummary>>,
  section: Readonly<Ref<HTMLElement | null>>,
  fallback: () => HTMLElement | null,
): Readonly<ShallowRef<readonly PendingAsk[]>> {
  const live = computed(() => pendingAsks(session.value));
  const asks = shallowRef<readonly PendingAsk[]>(live.value);

  function cards(): Element[] {
    return [...(section.value?.querySelectorAll('[data-test="pending-ask"]') ?? [])];
  }

  watch(live, async (next) => {
    const before = cardFocus(section.value, cards(), ids(asks.value));
    asks.value = next;
    if (!before.inside) return;
    await nextTick();
    restoreCardFocus(before, cards(), ids(next), () =>
      section.value?.isConnected === true ? section.value : fallback(),
    );
  });

  return asks;
}
