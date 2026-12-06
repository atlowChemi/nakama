import {
  computed,
  onScopeDispose,
  readonly,
  type Ref,
  ref,
  type ShallowRef,
  shallowRef,
  triggerRef,
  watch,
} from 'vue';

import { commands, events, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import {
  applyChange,
  type ConversationState,
  emptyConversation,
  isOpenConversationError,
  openErrorText,
} from './conversation';
import { provideConversationImages } from './useConversationImages';
import { useWindowShown } from './useWindowShown';

export interface Conversation {
  /** The number the open conversation was opened under; it changes with each open. */
  readonly number: Readonly<Ref<number | null>>;
  /**
   * Which conversation the feed shows: it changes when another one shows, or when the one shown
   * was rewritten while the window was hidden, and the feed then starts again at the bottom. It
   * stays when the same conversation is opened again, so the reader keeps their place.
   */
  readonly feed: Readonly<Ref<number>>;
  /**
   * The conversation as read so far: its items and their keys, whether it is loaded, and whether
   * it can be read. Changed in place, and triggered after each change: an event copies nothing.
   */
  readonly state: Readonly<ShallowRef<ConversationState>>;
  /** Why it could not be opened, as a block; null when it opened. */
  readonly error: Readonly<Ref<{ title: string; hint: string } | null>>;
  /** Whether the item with `id` shows its body. Kept here, so a re-rendered item keeps it. */
  readonly expanded: (id: string) => boolean;
  /** Shows or hides an item's body. */
  readonly setExpanded: (id: string, open: boolean) => void;
  /** Opens a message's link outside the app (ADR 0003). */
  readonly openLink: (href: string) => void;
}

/** Opens a message's link outside the app; a refusal leaves nothing to show. */
function openLink(href: string): void {
  // The webview only lets http, https and mailto through.
  commands.openLink(href).catch(() => undefined);
}

/** A fresh number for each open, across every view: an old conversation's late events never match. */
let lastNumber = 0;

/**
 * The open `session`'s conversation (PRD 08 FR-3, FR-6): opened under a fresh number when the
 * session (or its transcript) changes, read as the backend sends it, and closed when another
 * opens or the view goes. Events of any other number are ignored, so a closed conversation's last
 * events change nothing. Nothing is read while Nakama hides the window (`visible` false): the
 * conversation closes, and opens again, read from the start, once the window shows. What was read
 * before stays in view meanwhile, and the new reading replaces it once it is all read: in place
 * when it only adds to it, so the reader keeps their place. A page that goes (a reload) closes it
 * too. The items below the caller can read their images (`provideConversationImages`), read
 * again after a reset. Call it in a component's setup.
 */
export function useConversation(
  session: Readonly<Ref<SessionSummary | null>>,
  visible: Readonly<Ref<boolean>> = useWindowShown(),
): Conversation {
  // The items read their images through the view (CNV-8). A rewritten transcript forgets them.
  const images = provideConversationImages(session);
  const number = ref<number | null>(null);
  const feed = ref(0);
  /**
   * The same conversation opened again, read here until it is all read: `state` keeps what was
   * read before, in view, meanwhile. Null when the open reads into `state` itself.
   */
  let staged: ConversationState | null = null;
  const state = shallowRef<ConversationState>(emptyConversation());
  const error = ref<{ title: string; hint: string } | null>(null);
  const open = shallowRef(new Set<string>());

  let disposed = false;
  let unlisten: (() => void) | null = null;
  const listening = events.conversationChanged
    .listen(({ payload }) => {
      if (payload.conversation !== number.value) return;
      if (staged) {
        applyChange(staged, payload.change);
        if (staged.loaded) {
          adopt(staged);
          staged = null;
        } else if (payload.change.event === 'unavailable') {
          // What was read before stays, marked as not current.
          state.value.unavailable = staged.unavailable;
          triggerRef(state);
        }
        return;
      }
      // A reset keeps which items are open: an item read again under its id shows as it did.
      // Its images are read again: another image may now be where one was.
      if (payload.change.event === 'reset') images.forget();
      applyChange(state.value, payload.change);
      triggerRef(state);
    })
    .then((stop) => {
      // The view went while the listener was being set up.
      if (disposed) stop();
      else unlisten = stop;
      return stop;
    });

  /**
   * Shows `next`, the conversation read again in full. When it only adds to what shows, the feed
   * keeps its items and the reader's place; otherwise (the transcript was rewritten meanwhile) it
   * starts again at the bottom.
   */
  function adopt(next: ConversationState): void {
    const before = state.value.keys;
    const grows =
      next.keys.length >= before.length && before.every((key, at) => next.keys[at] === key);
    if (!grows) {
      feed.value += 1;
      images.forget();
    } else if (next.keys.length === before.length) next.keys = before;
    state.value = next;
  }

  function close(): void {
    const old = number.value;
    number.value = null;
    if (old !== null) void commands.closeConversation(old);
  }

  async function start(target: SessionSummary): Promise<void> {
    lastNumber += 1;
    const opening = lastNumber;
    number.value = opening;
    try {
      // Listening first: the conversation's first events follow the open at once.
      await listening;
      if (number.value !== opening) return;
      await commands.openConversation(opening, target.key, null);
      // Another session opened meanwhile: its close may have run before this open did.
      if (number.value !== opening) void commands.closeConversation(opening);
    } catch (cause) {
      if (number.value !== opening) return;
      number.value = null;
      staged = null;
      error.value = isOpenConversationError(cause)
        ? openErrorText(cause, (target.transcript_path?.trim() ?? '') !== '')
        : { title: 'The conversation cannot be read', hint: String(cause) };
    }
  }

  // The session's id and transcript: a summary that changes otherwise is the same conversation.
  const target = computed(() => {
    const current = session.value;
    return current ? `${sessionId(current.key)}\n${current.transcript_path ?? ''}` : null;
  });

  /** The target last shown: a window shown again reopens it without forgetting what is open. */
  let shown: string | null = null;
  watch(
    [target, visible],
    ([next, showing]) => {
      close();
      staged = null;
      const again = next === shown;
      if (!again) {
        shown = next;
        state.value = emptyConversation();
        open.value = new Set();
        feed.value += 1;
      }
      error.value = null;
      if (!session.value || !showing) return;
      // Shown again: read it in the background, and keep what was read in view until then.
      if (again && state.value.loaded) staged = emptyConversation();
      void start(session.value);
    },
    { immediate: true },
  );

  // A reload or a page that goes: the backend would read on for a page that is no longer there.
  const leave = (): void => {
    close();
  };
  window.addEventListener('pagehide', leave);

  onScopeDispose(() => {
    disposed = true;
    window.removeEventListener('pagehide', leave);
    close();
    unlisten?.();
    unlisten = null;
  });

  function setExpanded(id: string, show: boolean): void {
    const next = new Set(open.value);
    if (show) next.add(id);
    else next.delete(id);
    open.value = next;
  }

  return {
    number: readonly(number),
    feed: readonly(feed),
    state,
    error: readonly(error),
    expanded: (id) => open.value.has(id),
    setExpanded,
    openLink,
  };
}
