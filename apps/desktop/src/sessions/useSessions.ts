import type { UnlistenFn } from '@tauri-apps/api/event';
import {
  computed,
  type ComputedRef,
  getCurrentScope,
  onScopeDispose,
  type Ref,
  ref,
  shallowRef,
} from 'vue';

import {
  commands,
  events,
  type SessionKey,
  type SessionsChanged,
  type SessionsError,
  type SessionsRemoved,
  type SessionSummary,
} from '../bindings';

/** A session's key as one string, `<source>:<id>`, for maps and `:key` bindings. */
export function sessionId(key: SessionKey): string {
  return `${key.source}:${key.id}`;
}

/** The newest first, as `list_sessions` orders them: by last activity, then by key. */
function byLastActivity(a: SessionSummary, b: SessionSummary): number {
  return (
    b.last_event_at - a.last_event_at ||
    a.key.source.localeCompare(b.key.source) ||
    a.key.id.localeCompare(b.key.id)
  );
}

function isSessionsError(cause: unknown): cause is SessionsError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    (cause.kind === 'unavailable' || cause.kind === 'storage')
  );
}

/**
 * A failure as a `SessionsError`: the commands reject with one, while Tauri itself rejects with a
 * string (for example when the app has no backend).
 */
function toSessionsError(cause: unknown): SessionsError {
  if (isSessionsError(cause)) return cause;
  return { kind: 'storage', message: cause instanceof Error ? cause.message : String(cause) };
}

export interface Sessions {
  /** Every session, most recently active first. Empty until the first load. */
  readonly sessions: ComputedRef<readonly SessionSummary[]>;
  /** Each session by {@link sessionId}. */
  readonly byId: Readonly<Ref<ReadonlyMap<string, SessionSummary>>>;
  /** True until the first list arrives or fails. */
  readonly loading: Readonly<Ref<boolean>>;
  /** Why the last load failed; cleared by the next successful one. */
  readonly error: Readonly<Ref<SessionsError | null>>;
  /** Lists the sessions again, keeping the live updates. */
  readonly reload: () => Promise<void>;
}

/** An event to apply: changed summaries, or sessions retention deleted. */
type Update = { changed: SessionsChanged } | { removed: SessionsRemoved };

/**
 * The sessions, kept live: loads them through `list_sessions`, then applies every
 * `sessions_changed` event, which carries the new summary of each session that changed and the
 * keys of sessions the ignore list now hides (dropped), and every `sessions_removed` event, which
 * names the sessions retention deleted.
 *
 * It listens before it lists, so no change is lost between the two, and holds back the events that
 * arrive while a list is in flight until the list is in. A summary older than the one shown (an
 * earlier `last_event_at`) is skipped, so a held-back event never undoes a newer list.
 *
 * Call it inside a component's setup or an `effectScope`: it stops listening when that scope ends.
 */
export function useSessions(): Sessions {
  const byId = shallowRef<ReadonlyMap<string, SessionSummary>>(new Map());
  const loading = ref(true);
  const error = ref<SessionsError | null>(null);
  const sessions = computed(() => [...byId.value.values()].toSorted(byLastActivity));

  // Lists in flight, and the events that arrived meanwhile, applied once the last one is in.
  let listing = 0;
  let held: Update[] = [];
  let unlisten: UnlistenFn[] = [];
  let disposed = false;

  function apply({ sessions: changed, hidden = [] }: SessionsChanged): void {
    if (changed.length === 0 && hidden.length === 0) return;
    const next = new Map(byId.value);
    // Ignored now (the ignore list changed, or the session's repository resolved onto an ignored
    // folder): the backend never sends these again until they are shown again.
    for (const key of hidden) next.delete(sessionId(key));
    for (const summary of changed) {
      const id = sessionId(summary.key);
      const shown = next.get(id);
      // Equal times replace on purpose: the backend sends a session again with the same state when
      // its project folder resolves, and events always carry the backend's newest state. (The
      // order key would not tell more: a late fact changes a state without changing its newest
      // event.)
      if (shown && summary.last_event_at < shown.last_event_at) continue;
      next.set(id, summary);
    }
    byId.value = next;
  }

  function remove(removed: readonly SessionKey[]): void {
    if (removed.length === 0) return;
    const next = new Map(byId.value);
    for (const key of removed) next.delete(sessionId(key));
    byId.value = next;
  }

  function update(event: Update): void {
    if ('changed' in event) apply(event.changed);
    else remove(event.removed.sessions);
  }

  function onUpdate(event: Update): void {
    if (listing > 0) held.push(event);
    else update(event);
  }

  async function reload(): Promise<void> {
    listing += 1;
    try {
      const listed = await commands.listSessions();
      byId.value = new Map(listed.map((summary) => [sessionId(summary.key), summary]));
      error.value = null;
    } catch (cause) {
      error.value = toSessionsError(cause);
    } finally {
      listing -= 1;
      if (listing === 0) {
        const pending = held;
        held = [];
        for (const event of pending) update(event);
      }
      loading.value = false;
    }
  }

  async function start(): Promise<void> {
    try {
      const listening = await Promise.allSettled([
        events.sessionsChanged.listen((event) => {
          onUpdate({ changed: event.payload });
        }),
        events.sessionsRemoved.listen((event) => {
          onUpdate({ removed: event.payload });
        }),
      ]);
      const stops = listening.flatMap((result) =>
        result.status === 'fulfilled' ? [result.value] : [],
      );
      const failed = listening.find(
        (result): result is PromiseRejectedResult => result.status === 'rejected',
      );
      // The scope ended while the listeners were being set up, or one could not be set up.
      if (disposed || failed) for (const stop of stops) stop();
      else unlisten = stops;
      if (failed) throw failed.reason;
    } catch (cause) {
      error.value = toSessionsError(cause);
      loading.value = false;
      return;
    }
    if (!disposed) await reload();
  }

  if (getCurrentScope()) {
    onScopeDispose(() => {
      disposed = true;
      for (const stop of unlisten) stop();
      unlisten = [];
    });
  } else if (import.meta.env.DEV) {
    console.warn('useSessions() was called outside a component or effectScope: it never stops.');
  }
  void start();

  return { sessions, byId, loading, error, reload };
}
