const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export type TimeUnit = 's' | 'm' | 'h' | 'd';

export interface ElapsedParts {
  readonly value: number;
  readonly unit: TimeUnit;
}

const UNIT_NAMES: Record<TimeUnit, string> = {
  s: 'second',
  m: 'minute',
  h: 'hour',
  d: 'day',
};

/**
 * Splits an elapsed time into the largest whole unit, rounding down as the boards do: 40s, 2m, 1h,
 * 3h, then days. A time in the future (clock skew between producer and app) counts as 0s.
 */
export function elapsedParts(elapsedMs: number): ElapsedParts {
  const ms = Number.isFinite(elapsedMs) ? Math.max(0, elapsedMs) : 0;
  if (ms < MINUTE) return { value: Math.floor(ms / SECOND), unit: 's' };
  if (ms < HOUR) return { value: Math.floor(ms / MINUTE), unit: 'm' };
  if (ms < DAY) return { value: Math.floor(ms / HOUR), unit: 'h' };
  return { value: Math.floor(ms / DAY), unit: 'd' };
}

/** The visible form: "4m", or "4m ago". */
export function formatShort({ value, unit }: ElapsedParts, ago = false): string {
  return `${value}${unit}${ago ? ' ago' : ''}`;
}

/** The spoken form for assistive technology: "4 minutes", or "4 minutes ago". */
export function formatLong({ value, unit }: ElapsedParts, ago = false): string {
  const name = UNIT_NAMES[unit];
  return `${value} ${value === 1 ? name : `${name}s`}${ago ? ' ago' : ''}`;
}
