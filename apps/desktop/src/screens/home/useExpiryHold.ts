import { HOLD_MAX_MS, type Hold, useHold } from '@nakama/ui/focus/useHold';
import { type Ref, ref, watch } from 'vue';

export { HOLD_MAX_MS, type Hold, useHold } from '@nakama/ui/focus/useHold';

export interface ExpiryHold extends Hold {
  /**
   * The time, in epoch milliseconds, sessions leave Home by: the clock, or while the hold is on,
   * the time it began (at most {@link HOLD_MAX_MS} behind the clock).
   */
  readonly clock: Readonly<Ref<number>>;
}

/**
 * Holds back sessions leaving Home while the user points at or works in `section` ({@link useHold}),
 * so rows do not move under them (PRD 07 FR-8): the clock they leave by stops while the hold is on,
 * and never lags the real one by more than {@link HOLD_MAX_MS}. Call it in a component's setup.
 */
export function useExpiryHold(
  section: Readonly<Ref<HTMLElement | null>>,
  now: Readonly<Ref<number>>,
): ExpiryHold {
  const { held, onPointer, onFocus } = useHold(section, now);
  const clock = ref(now.value);
  let heldAt: number | null = null;

  function update(): void {
    const at = Math.max(now.value, Date.now());
    if (!held.value) {
      heldAt = null;
      clock.value = at;
      return;
    }
    heldAt ??= at;
    clock.value = Math.max(heldAt, at - HOLD_MAX_MS);
  }

  // After useHold's own watcher on `now`, which was set up first.
  watch([now, held], update, { flush: 'sync' });

  return { clock, held, onPointer, onFocus };
}
