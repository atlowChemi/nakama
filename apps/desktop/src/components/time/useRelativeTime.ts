import { computed, type ComputedRef, type MaybeRefOrGetter, toValue } from 'vue';

import { elapsedParts, formatLong, formatShort } from './format';
import { useNow } from './useNow';

export interface RelativeTime {
  /** Visible text, such as "4m" or "4m ago". */
  readonly short: ComputedRef<string>;
  /** Spoken text, such as "4 minutes" or "4 minutes ago". */
  readonly long: ComputedRef<string>;
  /** The instant as an ISO 8601 string, for `<time datetime>`; undefined when it is not a time. */
  readonly iso: ComputedRef<string | undefined>;
}

/**
 * Live time elapsed since an instant given in epoch microseconds, the unit of every timestamp on the
 * wire (`timestamp_us`). Each result is a string, so it only changes, and only re-renders its
 * reader, when the text changes.
 */
export function useRelativeTime(
  sinceUs: MaybeRefOrGetter<number>,
  ago: MaybeRefOrGetter<boolean> = false,
): RelativeTime {
  const now = useNow();
  const sinceMs = computed(() => toValue(sinceUs) / 1000);
  const parts = computed(() => elapsedParts(now.value - sinceMs.value));
  return {
    short: computed(() => formatShort(parts.value, toValue(ago))),
    long: computed(() => formatLong(parts.value, toValue(ago))),
    iso: computed(() =>
      Number.isFinite(sinceMs.value) ? new Date(sinceMs.value).toISOString() : undefined,
    ),
  };
}
