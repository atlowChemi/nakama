import { type Ref, shallowRef } from 'vue';

import {
  commands,
  type DecidedPermission,
  events,
  type PendingPermission,
  type PermissionChoice,
} from '../bindings';
import { listenInScopeReady } from '../installer/connection';
import {
  type Attempts,
  failureOf,
  NO_ATTEMPTS,
  type PermissionReply,
  type PermissionWait,
  replyOf,
  waitKey,
} from './permissions';

/** How many decisions made in this window are kept until the backend reports them. */
const MAX_LOCAL = 64;

export interface Permissions {
  /** The requests Nakama holds, oldest first. */
  readonly pending: Readonly<Ref<readonly PendingPermission[]>>;
  /** How `wait`'s card can be answered right now. Reactive. */
  readonly replyOf: (wait: PermissionWait) => PermissionReply;
  /** Answers `wait`'s held request `id` with `choice`; never rejects (a failure shows on the card). */
  readonly decide: (wait: PermissionWait, id: string, choice: PermissionChoice) => Promise<void>;
}

function withEntry<K, V>(map: ReadonlyMap<K, V>, key: K, value: V | undefined): Map<K, V> {
  const next = new Map(map);
  if (value === undefined) next.delete(key);
  else next.set(key, value);
  return next;
}

/**
 * The permission requests Nakama holds and the last ones decided in Nakama, from any window, kept
 * live from `pending_permissions_changed` (RPL-2). It listens before it lists, so no change is
 * lost; a change that arrives while the list is in flight wins over it. Without a backend (a
 * story that sets none up, a plain browser) nothing is held, and every card says to answer in
 * the session.
 *
 * The backend closes a wait once answered, but a card the hold keeps in place still says what was
 * chosen, in every window. A decision made in this window counts at once, before the backend's
 * report of it arrives. Call it in a component's setup.
 */
export function usePermissions(): Permissions {
  const pending = shallowRef<readonly PendingPermission[]>([]);
  const decided = shallowRef<readonly DecidedPermission[]>([]);
  const local = shallowRef<readonly DecidedPermission[]>([]);
  const attempts = shallowRef<Attempts>(NO_ATTEMPTS);
  let changed = false;

  void (async () => {
    await listenInScopeReady(() =>
      events.pendingPermissionsChanged.listen((event) => {
        changed = true;
        pending.value = event.payload.pending;
        decided.value = event.payload.decided;
      }),
    );
    try {
      const listed = await commands.listPendingPermissions();
      if (!changed && Array.isArray(listed.pending)) {
        pending.value = listed.pending;
        decided.value = Array.isArray(listed.decided) ? listed.decided : [];
      }
    } catch {
      // No backend: nothing is held.
    }
  })();

  async function decide(wait: PermissionWait, id: string, choice: PermissionChoice) {
    const current = attempts.value;
    if (current.sending.has(id)) return;
    attempts.value = {
      sending: withEntry(current.sending, id, choice),
      failed: withEntry(current.failed, id, undefined),
      waits: withEntry(current.waits, id, waitKey(wait)),
    };
    const request = pending.value.find((held) => held.id === id);
    let failure: ReturnType<typeof failureOf> | undefined;
    try {
      await commands.decidePermission(id, wait.sinceUs, choice);
      if (request) local.value = [...local.value, { request, choice }].slice(-MAX_LOCAL);
    } catch (cause: unknown) {
      failure = failureOf(cause);
    }
    const after = attempts.value;
    attempts.value = {
      sending: withEntry(after.sending, id, undefined),
      failed: withEntry(after.failed, id, failure),
      waits: failure === undefined ? withEntry(after.waits, id, undefined) : after.waits,
    };
  }

  /** The backend's decisions, and this window's it has not reported yet. */
  function allDecided(): readonly DecidedPermission[] {
    const reported = new Set(decided.value.map((entry) => entry.request.id));
    const unreported = local.value.filter((entry) => !reported.has(entry.request.id));
    return unreported.length === 0 ? decided.value : [...decided.value, ...unreported];
  }

  return {
    pending,
    replyOf: (wait) => replyOf(wait, pending.value, allDecided(), attempts.value),
    decide,
  };
}
