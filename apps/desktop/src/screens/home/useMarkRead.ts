import { nextTick, type Ref, readonly, ref, shallowRef, watch } from 'vue';

import { commands, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import { HOLD_MAX_MS } from './useExpiryHold';

export interface MarkRead {
  /**
   * Sessions that stopped being Unread while the hold was on, by {@link sessionId}: their rows
   * still sort as Unread, so they keep their place (PRD 07 FR-8).
   */
  readonly keptUnread: Readonly<Ref<ReadonlySet<string>>>;
  /** Why marking a session read failed, in words; null when nothing failed. */
  readonly error: Readonly<Ref<string | null>>;
  /**
   * Marks `session` read through the message its row showed (`last_message_at`), so a message that
   * arrives meanwhile stays Unread (PRD 03 FR-18b).
   */
  readonly markRead: (session: SessionSummary) => Promise<void>;
}

function describe(cause: unknown): string {
  if (typeof cause === 'object' && cause !== null && 'kind' in cause) {
    if (cause.kind === 'unavailable') return 'Nakama could not open its session database.';
    if ('message' in cause && typeof cause.message === 'string') return cause.message;
  }
  return String(cause);
}

/**
 * Mark as read for Home's rows (PRD 07 FR-5a), and the rows just read kept in place: a row that
 * stops being Unread while `held` (the pointer or focus is in Projects, see `useHold`) keeps
 * sorting as Unread until the hold ends, and at most {@link HOLD_MAX_MS}, then moves down among
 * the Idle rows. Whatever cleared Unread (Mark as read, or the conversation read elsewhere), the
 * row does not move under the user. Call it in a component's setup.
 */
export function useMarkRead(
  sessions: Readonly<Ref<readonly SessionSummary[]>>,
  held: Readonly<Ref<boolean>>,
  now: Readonly<Ref<number>>,
): MarkRead {
  /** Each kept session, with when it stopped being Unread (epoch milliseconds). */
  let kept = new Map<string, number>();
  const keptUnread = shallowRef<ReadonlySet<string>>(new Set());
  const error = ref<string | null>(null);
  let unreadBefore = new Set(
    sessions.value.filter((session) => session.unread).map((session) => sessionId(session.key)),
  );

  function publish(next: Map<string, number>): void {
    const same = next.size === kept.size && [...next.keys()].every((id) => kept.has(id));
    kept = next;
    if (!same) keptUnread.value = new Set(next.keys());
  }

  /** Drops what is no longer held, or has been held for {@link HOLD_MAX_MS}. */
  function prune(at: number): void {
    if (kept.size === 0) return;
    if (!held.value) {
      publish(new Map());
      return;
    }
    publish(new Map([...kept].filter(([, since]) => at - since < HOLD_MAX_MS)));
  }

  watch(
    sessions,
    (list) => {
      const at = Date.now();
      const next = new Map<string, number>();
      const unreadNow = new Set<string>();
      for (const session of list) {
        const id = sessionId(session.key);
        if (session.unread) {
          unreadNow.add(id);
          continue;
        }
        // Only a row that is still Idle stays: any other change of status shows at once.
        if (session.status !== 'idle') continue;
        const since = kept.get(id) ?? (held.value && unreadBefore.has(id) ? at : undefined);
        if (since !== undefined) next.set(id, since);
      }
      unreadBefore = unreadNow;
      publish(next);
      prune(at);
    },
    { flush: 'sync' },
  );
  watch(
    [held, now],
    () => {
      prune(Math.max(now.value, Date.now()));
    },
    { flush: 'sync' },
  );

  async function markRead(session: SessionSummary): Promise<void> {
    try {
      await commands.markSessionRead(session.key, session.last_message_at);
      error.value = null;
    } catch (cause) {
      error.value = `The session could not be marked read: ${describe(cause)}`;
    }
  }

  return { keptUnread, error: readonly(error), markRead };
}

/**
 * Keeps keyboard focus on a row marked read: its Mark as read button goes once the session is no
 * longer Unread, which would drop focus to the page, so focus moves to the row's `link`. Call it
 * in the row's setup.
 */
export function useFocusAfterRead(
  unread: Readonly<Ref<boolean>>,
  button: Readonly<Ref<{ $el: Element } | null>>,
  link: Readonly<Ref<HTMLElement | null>>,
): void {
  // Before the row renders without the button, while it may still have focus.
  watch(
    unread,
    (isUnread) => {
      const element = button.value?.$el;
      if (isUnread || !element || element !== element.ownerDocument.activeElement) return;
      void nextTick(() => link.value?.focus());
    },
    { flush: 'pre' },
  );
}
