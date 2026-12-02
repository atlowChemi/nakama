import { computed, type ComputedRef } from 'vue';

import { type Need, needsOf } from './needs';
import { useHomeSessions } from './useHomeSessions';
import { useHomeDir } from './useProjects';

/**
 * The Needs you cards, kept live from `sessions_changed` through the sessions Home shares
 * ({@link useHomeSessions}): a card appears when a session starts waiting and leaves when the
 * wait is answered. Call it in a component's setup.
 */
export function useNeeds(): ComputedRef<readonly Need[]> {
  const { sessions } = useHomeSessions();
  const home = useHomeDir();
  return computed(() => needsOf(sessions.value, { home: home.value }));
}
