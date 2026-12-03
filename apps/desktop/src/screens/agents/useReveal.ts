import { readonly, type Ref, ref, watch } from 'vue';

import { commands, type RevealError, type SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import { revealErrorText } from './details';

export interface Reveal {
  /** Why the transcript could not be revealed, in words; null when nothing failed. */
  readonly error: Readonly<Ref<string | null>>;
  /** Selects the session's transcript file in Finder (PRD 08 FR-10, AC-7). */
  readonly reveal: () => Promise<void>;
}

const KINDS = new Set<string>([
  'unavailable',
  'storage',
  'no_session',
  'no_transcript',
  'missing',
  'failed',
]);

/** Whether `cause` is the command's `RevealError`. */
function isRevealError(cause: unknown): cause is RevealError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    typeof cause.kind === 'string' &&
    KINDS.has(cause.kind)
  );
}

/**
 * Reveal transcript in Finder for the open `session`: the backend looks its transcript up by the
 * session's key, so the webview never names a path. A failure says why, until the next attempt or
 * another session opens. Call it in a component's setup.
 */
export function useReveal(session: Readonly<Ref<SessionSummary | null>>): Reveal {
  const error = ref<string | null>(null);

  /** The open session's id: another session's failure is not this one's. */
  const openId = () => (session.value ? sessionId(session.value.key) : null);

  // Another session: the last one's failure is not this one's.
  watch(openId, () => {
    error.value = null;
  });

  async function reveal(): Promise<void> {
    const target = session.value;
    if (!target) return;
    const id = sessionId(target.key);
    error.value = null;
    try {
      await commands.revealTranscript(target.key);
    } catch (cause) {
      // Only while that session is still the open one.
      if (openId() === id) {
        error.value = isRevealError(cause) ? revealErrorText(cause) : String(cause);
      }
    }
  }

  return { error: readonly(error), reveal };
}
