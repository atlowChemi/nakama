import { computed, type ComputedRef, type MaybeRefOrGetter, toValue } from 'vue';

/**
 * A session's status, as the reducer in `crates/nakama-core` derives it (spec: Data model and
 * schema › Session status). The package never imports the app's generated bindings (ADR 0002), so
 * it declares the type itself; the app checks that its `bindings.ts` type is the same one
 * (`apps/desktop/tests/shared-types.test.ts`), so a new status fails there until it is added here.
 */
export type SessionStatus = 'needs_you' | 'working' | 'idle' | 'ended';

/**
 * What a status pill or dot shows: the session's status, or Unread, a presentation state layered on
 * Idle (PRD 03 FR-18b, spec question Q29). Unread never drives the menu bar badge.
 */
export type DisplayStatus = SessionStatus | 'unread';

/** The dot's shape. Each status has its own, so status never relies on hue (PRD 06 FR-13). */
export type DotShape = 'solid' | 'spinning-ring' | 'ring' | 'ring-dot' | 'dash';

/** The color set a status uses: `pill--<tone>` on a pill, `dot-tone--<tone>` on a dot. */
export type StatusTone = 'needs-you' | 'working' | 'idle' | 'unread' | 'ended';

export interface StatusAppearance {
  /** The label a pill shows, as written on the design boards. */
  readonly label: string;
  readonly shape: DotShape;
  readonly tone: StatusTone;
}

/**
 * Needs you, Working and Idle follow the design boards. Unread and Ended have no board yet
 * (SHL-D2): their shapes and colors are provisional, picked to differ from the others in shape and
 * without a status hue (amber and blue keep their meaning).
 */
export const STATUS_APPEARANCE: Readonly<Record<DisplayStatus, StatusAppearance>> = {
  needs_you: { label: 'Needs you', shape: 'solid', tone: 'needs-you' },
  working: { label: 'Working', shape: 'spinning-ring', tone: 'working' },
  idle: { label: 'Idle', shape: 'ring', tone: 'idle' },
  unread: { label: 'Unread', shape: 'ring-dot', tone: 'unread' },
  ended: { label: 'Ended', shape: 'dash', tone: 'ended' },
};

/** Unread shows only on Idle sessions; every other status wins over it. */
export function displayStatus(status: SessionStatus, unread = false): DisplayStatus {
  return status === 'idle' && unread ? 'unread' : status;
}

export interface StatusProps {
  status: SessionStatus;
  /** The session has a message you have not seen (PRD 03 FR-18b). Shows only on Idle. */
  unread?: boolean;
}

/** The appearance for a component's status props. */
export function useStatusAppearance(
  props: MaybeRefOrGetter<StatusProps>,
): ComputedRef<StatusAppearance> {
  return computed(() => {
    const { status, unread } = toValue(props);
    return STATUS_APPEARANCE[displayStatus(status, unread)];
  });
}
