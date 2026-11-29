import { homeDir } from '@tauri-apps/api/path';
import { computed, type ComputedRef, type Ref, ref } from 'vue';

import type { SessionsError } from '../../bindings';
import { useSessions } from '../../sessions/useSessions';
import { groupProjects, type Project } from './projects';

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
  /** The live sessions grouped into projects, most urgent first. */
  readonly projects: ComputedRef<readonly Project[]>;
  /** True until the first list of sessions arrives or fails. */
  readonly loading: Readonly<Ref<boolean>>;
  readonly error: Readonly<Ref<SessionsError | null>>;
}

/**
 * The Projects section's data, kept live from `sessions_changed` through {@link useSessions}.
 * Call it in a component's setup: it stops listening when the component unmounts.
 */
export function useProjects(): Projects {
  const { sessions, loading, error } = useSessions();
  const home = useHomeDir();
  const projects = computed(() => groupProjects(sessions.value, home.value));
  return { projects, loading, error };
}
