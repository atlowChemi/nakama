import { readonly, type Ref, ref, watch } from 'vue';

import { commands, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import { describeError } from '../home/errors';
import { usePageVisible } from './usePageVisible';

export interface MarkSeen {
  /** Why marking the session read failed, in words; null when nothing failed. */
  readonly error: Readonly<Ref<string | null>>;
  /** Mark as read (PRD 08 FR-2a): marks the open session read through its newest message. */
  readonly markRead: () => Promise<void>;
}

/**
 * Opening a session's conversation marks it seen (PRD 08 FR-2a, PRD 03 FR-18b): while `session`
 * is open and the page is shown, an Unread session is marked read through the message its summary
 * names (`last_message_at`), so one that arrives meanwhile stays Unread, and a newer message that
 * arrives while it stays open is marked in turn. Each message is asked for once while the session
 * stays open: when marking fails, the error shows and Mark as read tries again, as does opening the
 * session again. A page out of sight marks nothing until it is in sight again. That is the
 * webview's own visibility, not only Nakama hiding the window (`useWindowShown`, which the
 * conversation follows): a conversation covered by another window, or on another Space, has not
 * been seen, though it goes on being read. Call it in a component's setup.
 */
export function useMarkSeen(
  session: Readonly<Ref<SessionSummary | null>>,
  visible: Readonly<Ref<boolean>> = usePageVisible(),
): MarkSeen {
  const error = ref<string | null>(null);
  /** The session and message last asked for, so an unchanged summary is not marked again. */
  let asked: string | null = null;
  /** The open session's id: another session's error is not this one's. */
  let openId: string | null = null;

  async function mark(target: SessionSummary): Promise<void> {
    // A new attempt: the last failure no longer applies.
    error.value = null;
    try {
      await commands.markSessionRead(target.key, target.last_message_at);
    } catch (cause) {
      // Only while that session is still the open one.
      if (sessionId(target.key) === openId) {
        error.value = `The session could not be marked read: ${describeError(cause)}`;
      }
    }
  }

  watch(
    [session, visible],
    ([open, shown]) => {
      const id = open ? sessionId(open.key) : null;
      if (id !== openId) {
        // Another session: opening this one again asks again, even for the same message.
        openId = id;
        asked = null;
        error.value = null;
      }
      if (!open?.unread || !shown) return;
      const message = `${id}@${open.last_message_at ?? ''}`;
      if (message === asked) return;
      asked = message;
      void mark(open);
    },
    { immediate: true },
  );

  return {
    error: readonly(error),
    markRead: async () => {
      if (session.value) await mark(session.value);
    },
  };
}
