import { useNow } from '@nakama/ui/time/useNow';
import { homeDir } from '@tauri-apps/api/path';
import {
  computed,
  type ComputedRef,
  type MaybeRefOrGetter,
  nextTick,
  type Ref,
  ref,
  toValue,
} from 'vue';

import type { SessionsError, SessionSummary } from '../../bindings';
import {
  type ConnectionState,
  emptyState,
  type EmptyState,
  groupProjects,
  leftHomeHorizon,
  type Project,
} from './projects';
import { type ExpiryHold, useExpiryHold } from './useExpiryHold';
import { useHomeSessions } from './useHomeSessions';
import { useMarkRead } from './useMarkRead';
import { usePins } from './usePins';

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
   * rows do not move under it (PRD 07 FR-8); bind its handlers on the section. Other changes (new
   * sessions, status changes) still show at once.
   */
  readonly hold: Pick<ExpiryHold, 'onPointer' | 'onFocus'>;
  /** Why the pinned projects could not be read or changed; null when nothing failed. */
  readonly pinError: Readonly<Ref<string | null>>;
  /** Why marking a session read failed; null when nothing failed. */
  readonly markError: Readonly<Ref<string | null>>;
  /**
   * Marks a session read through the message its row showed (PRD 07 FR-5a). Its row keeps its
   * place while the pointer or focus is in Projects, at most 45 seconds (see `useMarkRead`).
   */
  readonly markRead: (session: SessionSummary) => Promise<void>;
  /**
   * Pins a project by its id when it is not pinned, else unpins it (PRD 07 FR-5b). Its card moves;
   * when its pin button had keyboard focus, the focus follows it.
   */
  togglePin(id: string): Promise<void>;
}

/** The cards in `section`, in order. */
function cardsIn(section: HTMLElement | null): HTMLElement[] {
  return [...(section?.querySelectorAll<HTMLElement>('[data-test="project"]') ?? [])];
}

/** The pin button of `card`, if it has one. */
function pinOf(card: HTMLElement | undefined): HTMLElement | null {
  return card?.querySelector<HTMLElement>('[data-test="pin-button"]') ?? null;
}

/**
 * The Projects section's data, kept live from `sessions_changed` through the sessions Home shares
 * ({@link useHomeSessions}).
 * Call it in a component's setup: it stops listening when the component unmounts. `connection`
 * says whether Claude Code is connected, for the empty state; unknown until INS-3. `section` is
 * the section's element, for the hold ({@link useExpiryHold}); `heading` its heading, which takes
 * focus when unpinning removes the focused card.
 */
export function useProjects(
  connection: MaybeRefOrGetter<ConnectionState> = 'unknown',
  section: Readonly<Ref<HTMLElement | null>> = ref(null),
  heading: Readonly<Ref<HTMLElement | null>> = ref(null),
): Projects {
  const { sessions, loading, error } = useHomeSessions();
  const home = useHomeDir();
  const now = useNow();
  const { clock, held, onPointer, onFocus } = useExpiryHold(section, now);
  const pins = usePins();
  const { keptUnread, error: markError, markRead } = useMarkRead(sessions, held, now);
  // Ended sessions leave Home an hour after they end, live: the horizon is the last instant one
  // left, so the cards regroup when another leaves rather than on every tick of the clock.
  const horizon = computed(() => leftHomeHorizon(sessions.value, clock.value * 1000));
  const projects = computed(() =>
    groupProjects(sessions.value, {
      home: home.value,
      nowUs: horizon.value,
      pins: pins.pinned.value,
      keptUnread: keptUnread.value,
    }),
  );
  // Sessions may all have ended long ago: then there are sessions but no project to show.
  const empty = computed(() => emptyState(sessions.value.length > 0, toValue(connection)));
  async function togglePin(id: string): Promise<void> {
    const cards = cardsIn(section.value);
    const index = cards.findIndex((card) => card.dataset['projectId'] === id);
    const button = pinOf(cards[index]);
    const focused = button !== null && button === button.ownerDocument.activeElement;
    await pins.toggle(id);
    if (!focused) return;
    // Moving the card in the DOM drops the focus inside it; follow it. Unpinned with no session
    // on Home, the card is gone: the pin button of the card now in its place, else of the one
    // before, else the section's heading.
    await nextTick();
    const after = cardsIn(section.value);
    const moved = after.find((card) => card.dataset['projectId'] === id);
    const target = moved ? pinOf(moved) : (pinOf(after[Math.min(index, after.length - 1)]) ?? null);
    (target ?? heading.value)?.focus();
  }
  return {
    projects,
    empty,
    loading,
    error,
    hold: { onPointer, onFocus },
    pinError: pins.error,
    markError,
    markRead,
    togglePin,
  };
}
