import {
  computed,
  onScopeDispose,
  readonly,
  type Ref,
  ref,
  shallowRef,
  triggerRef,
  watch,
} from 'vue';

import { commands, events, type Item, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import {
  applyChange,
  type ConversationState,
  emptyConversation,
  isOpenConversationError,
  openErrorText,
} from './conversation';

export interface Conversation {
  /** The number the open conversation was opened under; it changes with each open. */
  readonly number: Readonly<Ref<number | null>>;
  /** The open conversation's items, in order. */
  readonly items: Readonly<Ref<readonly Item[]>>;
  /** The items' ids, in order, for the feed. */
  readonly keys: Readonly<Ref<readonly string[]>>;
  /** The conversation as read so far: whether it is loaded, and whether it can be read. */
  readonly state: Readonly<Ref<ConversationState>>;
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
 * events change nothing. Call it in a component's setup.
 */
export function useConversation(session: Readonly<Ref<SessionSummary | null>>): Conversation {
  const number = ref<number | null>(null);
  const state = shallowRef<ConversationState>(emptyConversation());
  const error = ref<{ title: string; hint: string } | null>(null);
  const open = shallowRef(new Set<string>());

  let disposed = false;
  let unlisten: (() => void) | null = null;
  const listening = events.conversationChanged
    .listen(({ payload }) => {
      if (payload.conversation !== number.value) return;
      if (payload.change.event === 'reset') open.value = new Set();
      applyChange(state.value, payload.change);
      triggerRef(state);
    })
    .then((stop) => {
      // The view went while the listener was being set up.
      if (disposed) stop();
      else unlisten = stop;
      return stop;
    });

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
      error.value = isOpenConversationError(cause)
        ? openErrorText(cause)
        : { title: 'The conversation cannot be read', hint: String(cause) };
    }
  }

  // The session's id and transcript: a summary that changes otherwise is the same conversation.
  const target = computed(() => {
    const current = session.value;
    return current ? `${sessionId(current.key)}\n${current.transcript_path ?? ''}` : null;
  });

  watch(
    target,
    () => {
      close();
      state.value = emptyConversation();
      open.value = new Set();
      error.value = null;
      if (session.value) void start(session.value);
    },
    { immediate: true },
  );

  onScopeDispose(() => {
    disposed = true;
    close();
    unlisten?.();
    unlisten = null;
  });

  const items = computed<readonly Item[]>(() => [...state.value.items]);
  const keys = computed(() => items.value.map((item) => item.id));

  function setExpanded(id: string, show: boolean): void {
    const next = new Set(open.value);
    if (show) next.add(id);
    else next.delete(id);
    open.value = next;
  }

  return {
    number: readonly(number),
    items,
    keys,
    state,
    error: readonly(error),
    expanded: (id) => open.value.has(id),
    setExpanded,
    openLink,
  };
}
