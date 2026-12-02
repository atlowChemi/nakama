import { getCurrentScope, onScopeDispose, type Ref, ref, watch } from 'vue';

/**
 * How long sessions leaving Home wait for the pointer or keyboard focus: removal waits at most this
 * long after the last pointer movement or focus change in the section, and never lags the clock by
 * more than this, so Home never shows a session that ended more than an hour and this long ago.
 */
export const HOLD_MAX_MS = 45_000;

export interface Hold {
  /**
   * Whether the user is pointing at or working in the section: the pointer is over it or focus
   * is inside it, the window is in front and visible, and the pointer moved or focus changed
   * within {@link HOLD_MAX_MS}.
   */
  readonly held: Readonly<Ref<boolean>>;
  /** For the section's `pointerenter`, `pointermove` and `pointerleave`. */
  readonly onPointer: (event: PointerEvent) => void;
  /** For the section's `focusin` and `focusout`. */
  readonly onFocus: (event: FocusEvent) => void;
}

export interface ExpiryHold extends Pick<Hold, 'onPointer' | 'onFocus'> {
  /**
   * The time, in epoch milliseconds, sessions leave Home by: the clock, or while the hold is on,
   * the time it began (at most {@link HOLD_MAX_MS} behind the clock).
   */
  readonly clock: Readonly<Ref<number>>;
}

/** Whether the window is in front and visible: a hold only makes sense while the user looks. */
function windowActive(): boolean {
  return document.visibilityState !== 'hidden' && document.hasFocus();
}

/**
 * Whether the user points at or works in `section`, so what it shows should not move or leave
 * under them (PRD 07 FR-8). Focus is read from the document, since removing the focused element
 * fires no `focusout`. Re-checked on every tick of `now`, on window blur and on visibility
 * changes. Call it in a component's setup.
 */
export function useHold(
  section: Readonly<Ref<HTMLElement | null>>,
  now: Readonly<Ref<number>>,
): Hold {
  const held = ref(false);
  let pointerInside = false;
  let lastActivity = Number.NEGATIVE_INFINITY;

  function holding(at: number): boolean {
    if (at - lastActivity > HOLD_MAX_MS || !windowActive()) return false;
    const focused = document.activeElement;
    return pointerInside || (focused !== null && section.value?.contains(focused) === true);
  }

  function update(): void {
    held.value = holding(Math.max(now.value, Date.now()));
  }

  watch(now, update, { flush: 'sync' });
  if (getCurrentScope()) {
    window.addEventListener('blur', update);
    document.addEventListener('visibilitychange', update);
    onScopeDispose(() => {
      window.removeEventListener('blur', update);
      document.removeEventListener('visibilitychange', update);
    });
  }

  return {
    held,
    onPointer: (event) => {
      pointerInside = event.type !== 'pointerleave';
      lastActivity = Date.now();
      update();
    },
    onFocus: (event) => {
      lastActivity = Date.now();
      // Focus moving between rows: `focusout` comes first, while nothing has focus yet. Wait for
      // its `focusin`, or the hold would end and start again, dropping what left in between.
      const { currentTarget, relatedTarget } = event;
      const staying =
        event.type === 'focusout' &&
        currentTarget instanceof Node &&
        relatedTarget instanceof Node &&
        currentTarget.contains(relatedTarget);
      if (!staying) update();
    },
  };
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

  return { clock, onPointer, onFocus };
}
