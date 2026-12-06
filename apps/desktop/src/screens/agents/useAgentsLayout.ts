import { computed, nextTick, onScopeDispose, type Ref, ref, watch } from 'vue';

import { readPreference, STORAGE_KEYS, writePreference } from '../../shell/storage';

/**
 * The narrowest main area that keeps the details rail as a column beside the conversation (CNV-7):
 * the list (264 px), the conversation's centred column, and the rail (300 px). Narrower, the rail
 * opens over the conversation instead of squeezing it.
 */
export const RAIL_INLINE_MIN_WIDTH = 1080;

/** The session list's shortcut, ⌃⌘S (macOS's Show Sidebar), in ARIA's form and as shown. */
export const LIST_SHORTCUT = { aria: 'Control+Meta+S', text: '⌃⌘S' } as const;

/** The list toggle's name: what pressing it does. */
export function listToggleLabel(shown: boolean): string {
  return shown ? 'Hide session list' : 'Show session list';
}

/** The details toggle's name: what pressing it does. */
export function railToggleLabel(shown: boolean): string {
  return shown ? 'Hide details' : 'Show details';
}

/** Whether a key press is the list's shortcut: ⌃⌘S, with no other modifier. */
export function isListShortcut(event: KeyboardEvent): boolean {
  return (
    event.metaKey &&
    event.ctrlKey &&
    !event.altKey &&
    !event.shiftKey &&
    (event.code === 'KeyS' || event.key.toLowerCase() === 's')
  );
}

/**
 * Where Escape belongs to something else: a dialog, a menu or a list of options closes itself on it,
 * so the rail stays.
 */
const OWNS_ESCAPE =
  'dialog, [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';

/** Whether a key press is an Escape for the rail over the conversation, not for something else. */
export function isOverlayEscape(event: KeyboardEvent): boolean {
  if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return false;
  if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return false;
  const target = event.target;
  return !(target instanceof Element && target.closest(OWNS_ESCAPE));
}

/** The parts the layout moves focus between, by their `data-agents-part`. */
export type AgentsPart = 'list' | 'list-toggle' | 'rail' | 'rail-toggle';

/** The width of `element`, kept up to date; 0 until it is measured, and where it cannot be. */
function useWidth(element: Readonly<Ref<HTMLElement | null>>): Readonly<Ref<number>> {
  const width = ref(0);
  let observer: ResizeObserver | null = null;
  const stop = watch(
    element,
    (target) => {
      observer?.disconnect();
      observer = null;
      width.value = target?.clientWidth ?? 0;
      if (!target || typeof ResizeObserver === 'undefined') return;
      observer = new ResizeObserver(() => {
        width.value = target.clientWidth;
      });
      observer.observe(target);
    },
    { immediate: true, flush: 'post' },
  );
  onScopeDispose(() => {
    stop();
    observer?.disconnect();
  });
  return width;
}

export interface AgentsLayout {
  /** The main area is too narrow for the rail beside the conversation: it opens over it. */
  readonly narrow: Readonly<Ref<boolean>>;
  /** Whether the session list shows. It always does while no conversation is open. */
  readonly listShown: Readonly<Ref<boolean>>;
  /** Whether the details rail shows, beside or over the conversation. */
  readonly railShown: Readonly<Ref<boolean>>;
  /**
   * The rail lies over the conversation. The conversation is then inert, so neither the pointer
   * nor Tab reaches what the rail covers, and Escape anywhere in the window closes the rail
   * (unless a dialog or menu has focus: the Escape is its own).
   */
  readonly overlay: Readonly<Ref<boolean>>;
  /** Hides or shows the session list, while a conversation is open; the choice is remembered. */
  toggleList(): void;
  /**
   * Hides or shows the rail. On a wide window the choice is remembered; over the conversation it
   * starts closed every time, and opening it moves focus into it.
   */
  toggleRail(): void;
  /**
   * Closes the rail when it is over the conversation (Escape anywhere in the window). Focus in it
   * goes to its toggle.
   */
  closeOverlay(): void;
}

/**
 * The Agents screen's panels (CNV-7): the session list, which can be hidden beside an open
 * conversation (its toggle or ⌃⌘S), and the details rail, a column beside the conversation on a
 * wide main area and a panel over it on a narrow one. A panel that closes with focus in it hands
 * focus to its toggle. Call it in the screen's setup with its frame.
 */
export function useAgentsLayout(options: {
  /** The screen's frame: its width picks the rail's place, and it holds the parts. */
  frame: Readonly<Ref<HTMLElement | null>>;
  /** Whether a conversation is open: only then do the panels toggle. */
  open: () => boolean;
}): AgentsLayout {
  const { frame, open } = options;
  const width = useWidth(frame);
  // Unmeasured (0) reads as wide: the rail shows where it always did.
  const narrow = computed(() => width.value > 0 && width.value < RAIL_INLINE_MIN_WIDTH);

  const listHidden = ref(readPreference(STORAGE_KEYS.agentsListHidden) === 'true');
  const railOpen = ref(readPreference(STORAGE_KEYS.agentsRailOpen) !== 'false');
  const overlayOpen = ref(false);
  watch(listHidden, (value) => {
    writePreference(STORAGE_KEYS.agentsListHidden, String(value));
  });
  watch(railOpen, (value) => {
    writePreference(STORAGE_KEYS.agentsRailOpen, String(value));
  });
  const listShown = computed(() => !open() || !listHidden.value);
  const railShown = computed(() => open() && (narrow.value ? overlayOpen.value : railOpen.value));
  /** The rail lies over the conversation: the conversation is inert under it. */
  const overlay = computed(() => narrow.value && railShown.value);

  // Over the conversation, the rail starts closed: each time the screen shows, and whenever the
  // area turns narrow or wide again. A rail that goes with focus in it hands focus to its toggle.
  watch(narrow, () => {
    const hadFocus = holdsFocus('rail');
    overlayOpen.value = false;
    if (hadFocus) {
      void nextTick(() => {
        if (!railShown.value) part('rail-toggle')?.focus();
      });
    }
  });

  function part(name: AgentsPart): HTMLElement | null {
    return frame.value?.querySelector<HTMLElement>(`[data-agents-part="${name}"]`) ?? null;
  }

  function holdsFocus(name: AgentsPart): boolean {
    const element = part(name);
    return element !== null && element.contains(document.activeElement);
  }

  /** Focuses `name` once the change has rendered. */
  function focusLater(name: AgentsPart): void {
    void nextTick(() => {
      part(name)?.focus();
    });
  }

  function toggleList(): void {
    if (!open()) return;
    const hiding = listShown.value;
    const hadFocus = hiding && holdsFocus('list');
    listHidden.value = hiding;
    if (hadFocus) focusLater('list-toggle');
  }

  function setRail(shown: boolean): void {
    const hadFocus = !shown && holdsFocus('rail');
    if (narrow.value) overlayOpen.value = shown;
    else railOpen.value = shown;
    if (hadFocus) focusLater('rail-toggle');
    else if (shown && narrow.value) focusLater('rail');
  }

  function toggleRail(): void {
    if (open()) setRail(!railShown.value);
  }

  function closeOverlay(): void {
    if (narrow.value && overlayOpen.value) setRail(false);
  }

  // On the window, not the frame: Escape still closes the rail after a click on the inert
  // conversation, which leaves focus on the body, or with focus in the window's other parts.
  function onKeydown(event: KeyboardEvent): void {
    if (overlay.value && isOverlayEscape(event)) {
      event.preventDefault();
      closeOverlay();
      return;
    }
    if (!isListShortcut(event) || !open()) return;
    event.preventDefault();
    toggleList();
  }
  window.addEventListener('keydown', onKeydown);
  onScopeDispose(() => {
    window.removeEventListener('keydown', onKeydown);
  });

  return { narrow, listShown, railShown, overlay, toggleList, toggleRail, closeOverlay };
}
