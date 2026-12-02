/**
 * A backend command's error in words, for an alert: a `SessionsError` by its kind and message,
 * anything else as text.
 */
export function describeError(cause: unknown): string {
  if (typeof cause === 'object' && cause !== null && 'kind' in cause) {
    if (cause.kind === 'unavailable') return 'Nakama could not open its session database.';
    if ('message' in cause && typeof cause.message === 'string') return cause.message;
  }
  return String(cause);
}
