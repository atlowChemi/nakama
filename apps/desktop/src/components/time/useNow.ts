import { getCurrentScope, onScopeDispose, type Ref, shallowRef } from 'vue';

/** How often the shared clock ticks. Seconds are the finest unit a relative time shows. */
export const TICK_MS = 1000;

const now = shallowRef(Date.now());
let subscribers = 0;
let timer: ReturnType<typeof setInterval> | undefined;

function start(): void {
  now.value = Date.now();
  timer = setInterval(() => {
    now.value = Date.now();
  }, TICK_MS);
}

function stop(): void {
  clearInterval(timer);
  timer = undefined;
}

/**
 * The current time in epoch milliseconds, from one clock shared by every caller. The clock runs
 * while at least one caller's scope (usually a mounted component) is alive.
 *
 * Call it inside a component's setup or an `effectScope`. Outside one there is nothing to stop the
 * clock with, so it does not start, and the value it returns never ticks.
 *
 * Read it through a `computed` that yields a string or number: Vue only re-runs what depends on a
 * computed when its value changes, so a "4m" label re-renders once a minute, not every tick, and
 * nothing above it re-renders at all.
 */
export function useNow(): Readonly<Ref<number>> {
  if (!getCurrentScope()) {
    if (import.meta.env.DEV) {
      console.warn('useNow() was called outside a component or effectScope, so it will not tick.');
    }
    return now;
  }
  if (subscribers++ === 0) start();
  onScopeDispose(() => {
    if (--subscribers === 0) stop();
  });
  return now;
}
