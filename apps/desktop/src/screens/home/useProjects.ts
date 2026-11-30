import { homeDir } from '@tauri-apps/api/path';
import { computed, type ComputedRef, type MaybeRefOrGetter, type Ref, ref, toValue } from 'vue';

import type { SessionsError } from '../../bindings';
import { useNow } from '../../components/time/useNow';
import {
  type ConnectionState,
  emptyState,
  type EmptyState,
  groupProjects,
  leftHomeHorizon,
  type Project,
} from './projects';
import { useHomeSessions } from './useHomeSessions';

/**
 * The user's home directory, for writing paths as `~/…`. Null until it is known, and for good if
 * it cannot be read (paths then show in full).
 */
export function useHomeDir(): Readonly<Ref<string | null>> {
  const home = ref<string | null>(null);
  void loadHomeDir(home);
  return home;
}

async function loadHomeDir(home: Ref<string | null>): Promise<void> {
  try {
    const dir: unknown = await homeDir();
    if (typeof dir === 'string' && dir !== '') home.value = dir;
  } catch {
    // No path API (a plain browser): paths stay in full.
  }
}

export interface Projects {
  /** The live sessions grouped into projects, in a stable order. */
  readonly projects: ComputedRef<readonly Project[]>;
  /** What to say when there is no project to show. */
  readonly empty: ComputedRef<EmptyState>;
  /** True until the first list of sessions arrives or fails. */
  readonly loading: Readonly<Ref<boolean>>;
  readonly error: Readonly<Ref<SessionsError | null>>;
  /**
   * Holds back sessions leaving Home while the pointer or keyboard focus is in the section, so
   * rows do not move under it (PRD 07 FR-8). Call with `true` when it enters, `false` when it
   * leaves; what left meanwhile goes then. Other changes (new sessions, status changes) still
   * show at once.
   */
  readonly holdPointer: (inside: boolean) => void;
  /** The section's `focusin` and `focusout`: moving focus between its rows keeps the hold. */
  readonly holdFocus: (event: FocusEvent) => void;
}

/**
 * The Projects section's data, kept live from `sessions_changed` through the sessions Home shares
 * ({@link useHomeSessions}).
 * Call it in a component's setup: it stops listening when the component unmounts. `connection`
 * says whether Claude Code is connected, for the empty state; unknown until INS-3.
 */
export function useProjects(connection: MaybeRefOrGetter<ConnectionState> = 'unknown'): Projects {
  const { sessions, loading, error } = useHomeSessions();
  const home = useHomeDir();
  const now = useNow();
  // While the pointer or focus is in the section, the clock that sessions leave Home by stops at
  // the time it entered; sessions that ended long before still never show.
  const inside = { pointer: false, focus: false };
  const heldAt = ref<number | null>(null);
  const hold = (): void => {
    if (!inside.pointer && !inside.focus) heldAt.value = null;
    else heldAt.value ??= now.value;
  };
  // Ended sessions leave Home an hour after they end, live: the horizon is the last instant one
  // left, so the cards regroup when another leaves rather than on every tick of the clock.
  const horizon = computed(() =>
    leftHomeHorizon(sessions.value, (heldAt.value ?? now.value) * 1000),
  );
  const projects = computed(() =>
    groupProjects(sessions.value, { home: home.value, nowUs: horizon.value }),
  );
  // Sessions may all have ended long ago: then there are sessions but no project to show.
  const empty = computed(() => emptyState(sessions.value.length > 0, toValue(connection)));
  return {
    projects,
    empty,
    loading,
    error,
    holdPointer: (over) => {
      inside.pointer = over;
      hold();
    },
    holdFocus: (event) => {
      const { currentTarget, relatedTarget } = event;
      inside.focus =
        event.type === 'focusin' ||
        (currentTarget instanceof Node &&
          relatedTarget instanceof Node &&
          currentTarget.contains(relatedTarget));
      hold();
    },
  };
}
