import { getCurrentScope, onScopeDispose, type Ref, ref, watch } from 'vue';

/**
 * How long a hold lasts without the pointer moving or focus changing in the section: what it keeps
 * in place moves at most this long after the user's last activity there. Home's sessions leaving
 * the screen never lag the clock by more than this either.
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

/** Whether the window is in front and visible: a hold only makes sense while the user looks. */
function windowActive(): boolean {
  return document.visibilityState !== 'hidden' && document.hasFocus();
}

/**
 * Whether the user points at or works in `section`, so what it shows should not move or leave
 * under them (PRD 07 FR-8: Home's sections, the Agents list). Focus is read from the document,
 * since removing the focused element fires no `focusout`. Re-checked on every tick of `now`, on
 * window blur and on visibility changes. Call it in a component's setup.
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
