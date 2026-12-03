import { getCurrentScope, onScopeDispose, type Ref, ref, type ShallowRef, watch } from 'vue';

/** What the user clicks or types in, inside a row: its controls. */
const CONTROLS = 'a[href], button, input, select, textarea, [tabindex]';

export interface RovingFocusOptions {
  /** Picks the list's rows among its descendants, such as `[data-row]`. */
  readonly rows: string;
  /** Return on a row itself (not on a control inside it). */
  readonly onActivate?: (index: number) => void;
  /** Focus was in the list, and its last row went away: there is no row left to move it to. */
  readonly onEmptied?: () => void;
  /**
   * What identifies a row across updates, such as its `data-id`. With it, a focused row that was
   * moved (taken out of the document and put back elsewhere, which drops focus) gets focus back,
   * rather than the row that took its old place.
   */
  readonly key?: (row: HTMLElement) => string | undefined;
}

export interface RovingFocus {
  /** The row that holds the list's one tab stop. */
  readonly current: Readonly<Ref<number>>;
  /** Moves focus to the row at `index` (kept within the list); false when there is no row. */
  readonly focusRow: (index: number) => boolean;
  /** Arrow keys, Home and End between rows, and Return on a row. Bind it to the list's keydown. */
  readonly onKeydown: (event: KeyboardEvent) => void;
  /** Bind it to the list's focusin: the row focus moved into becomes the current one. */
  readonly onFocusin: (event: FocusEvent) => void;
  /** Bind it to the list's focusout. */
  readonly onFocusout: (event: FocusEvent) => void;
}

/**
 * A list with one tab stop (WAI-ARIA's roving tabindex): only the current row, and the controls
 * inside it, are in the tab order. Up and Down (and Home and End) move focus from row to row, so
 * Tab goes from a row through its own controls and then out of the list. Return on a row calls
 * `onActivate`.
 *
 * Rows come and go: when the focused row leaves the list, focus moves to the row that took its
 * place (the next one), or the new last row, or `onEmptied` when none is left. With `key`, a
 * focused row that only moved keeps focus.
 */
export function useRovingFocus(
  list: Readonly<ShallowRef<HTMLElement | null>>,
  options: RovingFocusOptions,
): RovingFocus {
  const current = ref(0);
  /** The row focus was in, while focus is in the list; null when it is elsewhere. */
  let focusedRow: number | null = null;
  /** That row's key, when rows have one. */
  let focusedKey: string | undefined;

  function rows(): HTMLElement[] {
    return list.value ? [...list.value.querySelectorAll<HTMLElement>(options.rows)] : [];
  }

  function rowOf(target: EventTarget | null): number {
    if (!(target instanceof Element)) return -1;
    return rows().findIndex((row) => row.contains(target));
  }

  /** Puts the current row, and only its controls, in the tab order. */
  function sync(): void {
    const all = rows();
    if (all.length > 0 && current.value >= all.length) current.value = all.length - 1;
    all.forEach((row, index) => {
      const inOrder = index === current.value;
      row.tabIndex = inOrder ? 0 : -1;
      for (const control of row.querySelectorAll<HTMLElement>(CONTROLS)) {
        control.tabIndex = inOrder ? 0 : -1;
      }
    });
  }

  function focusRow(index: number): boolean {
    const all = rows();
    if (all.length === 0) return false;
    current.value = Math.min(Math.max(index, 0), all.length - 1);
    sync();
    all[current.value]!.focus();
    return true;
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
    const index = rowOf(event.target);
    if (index < 0) return;
    const last = rows().length - 1;
    const next: Partial<Record<string, number>> = {
      ArrowDown: Math.min(index + 1, last),
      ArrowUp: Math.max(index - 1, 0),
      Home: 0,
      End: last,
    };
    const to = next[event.key];
    if (to !== undefined) {
      event.preventDefault();
      focusRow(to);
      return;
    }
    if (event.key === 'Enter' && event.target === rows()[index]) {
      event.preventDefault();
      options.onActivate?.(index);
    }
  }

  function onFocusin(event: FocusEvent): void {
    const index = rowOf(event.target);
    if (index < 0) return;
    focusedRow = index;
    focusedKey = options.key?.(rows()[index]!);
    if (index !== current.value) {
      current.value = index;
      sync();
    }
  }

  function onFocusout(event: FocusEvent): void {
    // Focus left for somewhere outside the list. Focus that just vanished (its row was removed)
    // has no related target and is handled when the row goes.
    if (event.relatedTarget instanceof Node && !list.value?.contains(event.relatedTarget)) {
      focusedRow = null;
      focusedKey = undefined;
    }
  }

  /** Rows changed: keep the tab stop on a row, and move focus off a row that went away. */
  function changed(): void {
    const active = list.value?.ownerDocument.activeElement;
    if (active && list.value?.contains(active)) {
      // Focus stayed on its row, whose index may have changed (a row above it went): the tab
      // stop follows it.
      const index = rowOf(active);
      if (index >= 0) {
        current.value = index;
        focusedRow = index;
        focusedKey = options.key?.(rows()[index]!);
      }
      sync();
      return;
    }
    sync();
    if (focusedRow === null) return;
    const lost = focusedRow;
    const lostKey = focusedKey;
    focusedRow = null;
    focusedKey = undefined;
    const moved =
      lostKey === undefined ? -1 : rows().findIndex((row) => options.key?.(row) === lostKey);
    if (moved >= 0) focusRow(moved);
    else if (!focusRow(lost)) options.onEmptied?.();
  }

  let observer: MutationObserver | null = null;
  const stop = watch(
    list,
    (element) => {
      observer?.disconnect();
      observer = null;
      if (!element) return;
      sync();
      observer = new MutationObserver(changed);
      observer.observe(element, { childList: true, subtree: true });
    },
    { immediate: true },
  );
  if (getCurrentScope()) {
    onScopeDispose(() => {
      stop();
      observer?.disconnect();
    });
  }

  return { current, focusRow, onKeydown, onFocusin, onFocusout };
}
