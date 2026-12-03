import type { FilterChip } from '@nakama/ui/chips/chips';
import { type Hold, useHold } from '@nakama/ui/focus/useHold';
import { useNow } from '@nakama/ui/time/useNow';
import {
  computed,
  type ComputedRef,
  type MaybeRefOrGetter,
  type Ref,
  ref,
  type ShallowRef,
  shallowRef,
  toValue,
  watch,
} from 'vue';

import type { SessionsError, SessionSummary } from '../../bindings';
import { type Sessions, useSessions } from '../../sessions/useSessions';
import {
  type AgentFilter,
  type AgentRow,
  agentRow,
  agentRows,
  capEnded,
  ENDED_PAGE,
  type FilterCounts,
  filterCounts,
  holdRows,
  inFilter,
  liveCount,
  type RoutedSession,
  selectedId,
  shownChips,
  type ShownRow,
} from './list';

export interface AgentsList {
  /** The chip in effect. */
  readonly filter: Ref<AgentFilter>;
  /** How many sessions each chip shows. */
  readonly counts: ComputedRef<FilterCounts>;
  /** The chips with their counts. */
  readonly chips: ComputedRef<readonly FilterChip[]>;
  /**
   * The rows the chip in effect shows, in order, with at most {@link ENDED_PAGE} Ended rows per
   * "Show more ended" (and always the selected one).
   */
  readonly rows: ComputedRef<readonly AgentRow[]>;
  /** How many Ended rows the chip in effect leaves out until "Show more ended". */
  readonly hidden: ComputedRef<number>;
  /** Shows {@link ENDED_PAGE} more Ended rows. */
  readonly showMore: () => void;
  /** How many Ended rows show: grows with each "Show more ended", back to a page on a new chip. */
  readonly limit: Readonly<Ref<number>>;
  /** A session's row as it now is, whatever the chip; undefined once Nakama no longer has it. */
  readonly latest: (id: string) => AgentRow | undefined;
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
 * When the route selects a session the chip in effect leaves out (a link from Home, a
 * notification or the popover), All comes into effect, so its row shows. Call it in a component's
 * setup.
 */
export function useAgentsList(
  routed: MaybeRefOrGetter<RoutedSession | null | undefined>,
  sessions: Sessions = useSessions(),
): AgentsList {
  const filter = ref<AgentFilter>('all');
  const counts = computed(() => filterCounts(sessions.sessions.value));
  const chips = computed(() => shownChips(counts.value, filter.value));
  const limit = ref(ENDED_PAGE);
  const selected = computed(() => selectedId(toValue(routed)));
  const capped = computed(() =>
    capEnded(agentRows(sessions.sessions.value, filter.value), limit.value, selected.value),
  );
  const rows = computed(() => capped.value.shown);
  const hidden = computed(() => capped.value.hidden);
  const live = computed(() => liveCount(sessions.sessions.value));
  const session = computed(() =>
    selected.value === null ? null : (sessions.byId.value.get(selected.value) ?? null),
  );
  const any = computed(() => sessions.sessions.value.length > 0);

  // A new chip starts again from one page of Ended rows.
  watch(filter, () => {
    limit.value = ENDED_PAGE;
  });

  // Once per selection, when its session is known: a later change of its status (it ends while
  // Working is in effect) does not switch the chip under the user.
  let revealed: string | null = null;
  watch(
    [selected, session],
    ([id, found]) => {
      if (id === null) revealed = null;
      if (id === null || found === null || revealed === id) return;
      revealed = id;
      if (!inFilter(found, filter.value)) filter.value = 'all';
    },
    { immediate: true },
  );

  function latest(id: string): AgentRow | undefined {
    const found = sessions.byId.value.get(id);
    return found ? agentRow(found) : undefined;
  }

  return {
    filter,
    counts,
    chips,
    rows,
    hidden,
    showMore: () => {
      limit.value += ENDED_PAGE;
    },
    limit,
    latest,
    live,
    selected,
    session,
    any,
    loading: sessions.loading,
    error: sessions.error,
  };
}

export interface HeldRows {
  /** The rows shown, with those that left the list while the hold was on kept in place. */
  readonly items: Readonly<Ref<readonly ShownRow[]>>;
  /** The chips shown: the Unread chip stays while the hold is on, even once nothing is Unread. */
  readonly chips: Readonly<Ref<readonly FilterChip[]>>;
  /** Bind on the list's section: see {@link useHold}. */
  readonly hold: Pick<Hold, 'onPointer' | 'onFocus'>;
}

/**
 * The rows `list` shows, held still while the pointer or focus is in `section` ({@link useHold}),
 * so a row does not move or leave under the user (PRD 07 FR-8): a row whose session changed
 * status out of the chip, or was removed, stays in its place, marked as left, and new rows join
 * at the end; once the hold ends, the rows are put in order. Picking a chip or showing more ended
 * rows is the user's own change, and shows the rows in order at once. The Unread chip holds its
 * place the same way: it stays, at zero, until the hold ends. Call it in a component's setup.
 */
export function useHeldRows(
  list: AgentsList,
  section: Readonly<Ref<HTMLElement | null>>,
): HeldRows {
  const now = useNow();
  const { held, onPointer, onFocus } = useHold(section, now);
  const items = shallowRef<readonly ShownRow[]>(holdRows([], list.rows.value, false));
  const view = (): string => `${list.filter.value}|${list.limit.value}`;
  let shownView = view();

  watch([list.rows, held], () => {
    const current = view();
    const keep = held.value && current === shownView;
    shownView = current;
    items.value = holdRows(items.value, list.rows.value, keep, list.latest);
  });

  const chips = shallowRef<readonly FilterChip[]>(list.chips.value);
  watch([list.counts, list.filter, held], () => {
    const unreadShown = chips.value.some((chip) => chip.id === 'unread');
    chips.value = shownChips(list.counts.value, list.filter.value, held.value && unreadShown);
  });

  return { items, chips, hold: { onPointer, onFocus } };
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
