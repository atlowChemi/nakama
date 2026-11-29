const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export type TimeUnit = 's' | 'm' | 'h' | 'd';

/** An elapsed time in its largest whole unit, or `now` for anything under a second. */
export type ElapsedParts =
  | { readonly unit: 'now' }
  | { readonly value: number; readonly unit: TimeUnit };

const JUST_NOW = 'just now';

const UNIT_NAMES: Record<TimeUnit, string> = {
  s: 'second',
  m: 'minute',
  h: 'hour',
  d: 'day',
};

/**
 * Splits an elapsed time into the largest whole unit, rounding down as the boards do: 40s, 2m, 1h,
 * 3h, then days. Under a second is "just now", and so is a time in the future (clock skew between
 * producer and app) or one that is not a number.
 */
export function elapsedParts(elapsedMs: number): ElapsedParts {
  const ms = Number.isFinite(elapsedMs) ? elapsedMs : 0;
  if (ms < SECOND) return { unit: 'now' };
  if (ms < MINUTE) return { value: Math.floor(ms / SECOND), unit: 's' };
  if (ms < HOUR) return { value: Math.floor(ms / MINUTE), unit: 'm' };
  if (ms < DAY) return { value: Math.floor(ms / HOUR), unit: 'h' };
  return { value: Math.floor(ms / DAY), unit: 'd' };
}

/** The visible form: "4m", "4m ago" or "just now". */
export function formatShort(parts: ElapsedParts, ago = false): string {
  if (parts.unit === 'now') return JUST_NOW;
  return `${parts.value}${parts.unit}${ago ? ' ago' : ''}`;
}

/** The spoken form for assistive technology: "4 minutes", "4 minutes ago" or "just now". */
export function formatLong(parts: ElapsedParts, ago = false): string {
  if (parts.unit === 'now') return JUST_NOW;
  const name = UNIT_NAMES[parts.unit];
  return `${parts.value} ${parts.value === 1 ? name : `${name}s`}${ago ? ' ago' : ''}`;
}
