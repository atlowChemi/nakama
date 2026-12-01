import { computed, type ComputedRef } from 'vue';

import { useNow } from '../../components/time/useNow';
import type { Sessions } from '../../sessions/useSessions';
import { dayStartUs, type HomeSummary, homeSummary } from './summary';

/**
 * Home's header line and counts, kept live: they follow the sessions, and "ended today" starts
 * again at midnight. Call it in a component's setup.
 */
export function useHomeSummary({ sessions }: Pick<Sessions, 'sessions'>): ComputedRef<HomeSummary> {
  const now = useNow();
  // A number that changes once a day, so the counts are not rebuilt on every tick of the clock.
  const today = computed(() => dayStartUs(now.value));
  return computed(() => homeSummary(sessions.value, { dayStartUs: today.value }));
}
