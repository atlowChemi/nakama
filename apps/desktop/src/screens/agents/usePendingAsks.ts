import { computed, nextTick, type Ref, type ShallowRef, shallowRef, watch } from 'vue';

import type { SessionSummary } from '../../bindings';
import { type PendingAsk, pendingAsks } from './pending';

/** The first control in `element`, to give focus to. */
function firstControl(element: Element | undefined): HTMLElement | null {
  return element?.querySelector<HTMLElement>('a[href], button') ?? null;
}

/**
 * The cards for what `session` waits on (CNV-5), kept live from its attention events: a card
 * appears when the session starts waiting and goes when the wait is answered. When a card with
 * keyboard focus goes, focus moves to the card now in its place, else the one before, else to
 * `fallback` (the conversation), as Home's Needs you does (PRD 07 FR-8). Cards are looked up in
 * `section`. Call it in a component's setup.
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
    const focused = document.activeElement;
    const at = cards().findIndex((card) => focused !== null && card.contains(focused));
    const focusedId = at === -1 ? null : asks.value[at]?.id;
    asks.value = next;
    if (focusedId === null || focusedId === undefined) return;
    if (next.some((ask) => ask.id === focusedId)) return;
    // The focused card went: removing it dropped focus to the page.
    await nextTick();
    const left = cards();
    (firstControl(left[Math.min(at, left.length - 1)]) ?? fallback())?.focus();
  });

  return asks;
}
