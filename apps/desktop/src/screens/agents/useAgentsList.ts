import type { FilterChip } from '@nakama/ui/chips/chips';
import {
  computed,
  type ComputedRef,
  type MaybeRefOrGetter,
  type Ref,
  ref,
  type ShallowRef,
  toValue,
  watch,
} from 'vue';

import type { SessionsError, SessionSummary } from '../../bindings';
import { type Sessions, useSessions } from '../../sessions/useSessions';
import {
  type AgentFilter,
  type AgentRow,
  agentRows,
  FILTERS,
  filterCounts,
  liveCount,
  type RoutedSession,
  selectedId,
} from './list';

export interface AgentsList {
  /** The chip in effect. */
  readonly filter: Ref<AgentFilter>;
  /** The chips with their counts. */
  readonly chips: ComputedRef<readonly FilterChip[]>;
  /** The rows the chip in effect shows, in order. */
  readonly rows: ComputedRef<readonly AgentRow[]>;
  /** How many sessions have not ended. */
  readonly live: ComputedRef<number>;
  /** The selected session's id, from the route; null when none is. */
  readonly selected: ComputedRef<string | null>;
  /** The selected session; null when none is selected, or Nakama has no session with its key. */
  readonly session: ComputedRef<SessionSummary | null>;
  /** Whether there is any session at all, whatever the chip. */
  readonly any: ComputedRef<boolean>;
  readonly loading: Readonly<Ref<boolean>>;
  readonly error: Readonly<Ref<SessionsError | null>>;
}

/**
 * The Agents list (CNV-2): the sessions, kept live, with the chip in effect and the session the
 * route selects. The chip is the screen's own state; the selection is the route's (PRD 08 FR-2).
 * Call it in a component's setup.
 */
export function useAgentsList(
  routed: MaybeRefOrGetter<RoutedSession | null | undefined>,
  sessions: Sessions = useSessions(),
): AgentsList {
  const filter = ref<AgentFilter>('all');
  const counts = computed(() => filterCounts(sessions.sessions.value));
  const chips = computed(() =>
    FILTERS.map(({ id, label }) => ({ id, label, count: counts.value[id] })),
  );
  const rows = computed(() => agentRows(sessions.sessions.value, filter.value));
  const live = computed(() => liveCount(sessions.sessions.value));
  const selected = computed(() => selectedId(toValue(routed)));
  const session = computed(() =>
    selected.value === null ? null : (sessions.byId.value.get(selected.value) ?? null),
  );
  const any = computed(() => sessions.sessions.value.length > 0);

  return {
    filter,
    chips,
    rows,
    live,
    selected,
    session,
    any,
    loading: sessions.loading,
    error: sessions.error,
  };
}

/**
 * Scrolls the selected row into view when it changes or the list first loads, as little as it
 * takes: a deep link may select a row far down the list. A row picked from the list is already in
 * view, so nothing moves. `rows` is the list element; each row carries its id as `data-id`.
 */
export function useRevealSelected(
  rows: Readonly<ShallowRef<HTMLElement | null>>,
  selected: Readonly<Ref<string | null>>,
  loading: Readonly<Ref<boolean>>,
): void {
  watch(
    [selected, loading, rows],
    ([id, busy, list]) => {
      if (id === null || busy || !list) return;
      const row = [...list.querySelectorAll<HTMLElement>('[data-id]')].find(
        (element) => element.dataset['id'] === id,
      );
      row?.scrollIntoView({ block: 'nearest' });
    },
    { flush: 'post' },
  );
}
