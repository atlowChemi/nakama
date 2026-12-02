import { useRovingFocus } from '@nakama/ui/focus/useRovingFocus';
import { nextTick, type ShallowRef } from 'vue';

/** The row elements of the popover's list (PopoverRow marks its row `data-row`). */
const ROWS = '[data-row]';
/** What can take focus in the popover when it has no rows. */
const FOCUSABLE = 'a[href], button:not([disabled])';

export interface PopoverFocus {
  readonly onKeydown: (event: KeyboardEvent) => void;
  readonly onFocusin: (event: FocusEvent) => void;
  readonly onFocusout: (event: FocusEvent) => void;
  /** Focus on the first row, the list scrolled to the top; else on the first button. */
  readonly focusStart: () => void;
}

/**
 * Focus in the popover (SHL-D1): it starts on the first row; Up and Down move between rows (one
 * tab stop for the list), Tab walks the focused row's buttons, Return opens the row. When the
 * focused row goes (answered elsewhere), focus moves to the next one, or, with none left, to the
 * first button of what shows instead.
 */
export function usePopoverFocus(
  list: Readonly<ShallowRef<HTMLElement | null>>,
  panel: Readonly<ShallowRef<HTMLElement | null>>,
  { activate }: { activate: (index: number) => void },
): PopoverFocus {
  function focusFirstButton(): void {
    panel.value?.querySelector<HTMLElement>(FOCUSABLE)?.focus();
  }

  const roving = useRovingFocus(list, {
    rows: ROWS,
    onActivate: activate,
    onEmptied: () => {
      // After the empty state replaces the list.
      void nextTick(focusFirstButton);
    },
  });

  function focusStart(): void {
    const body = panel.value?.querySelector<HTMLElement>('[data-panel-body]');
    if (body) body.scrollTop = 0;
    if (!roving.focusRow(0)) focusFirstButton();
  }

  return {
    onKeydown: roving.onKeydown,
    onFocusin: roving.onFocusin,
    onFocusout: roving.onFocusout,
    focusStart,
  };
}
