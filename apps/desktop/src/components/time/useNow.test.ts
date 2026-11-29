import { afterEach, describe, expect, it, vi } from 'vitest';
import { effectScope } from 'vue';

import { TICK_MS, useNow } from './useNow';

describe('useNow', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('ticks inside an effect scope and stops when the scope ends', () => {
    vi.useFakeTimers();
    const scope = effectScope();
    const now = scope.run(() => useNow())!;
    const first = now.value;

    vi.advanceTimersByTime(TICK_MS);
    expect(now.value).toBe(first + TICK_MS);

    scope.stop();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('warns in development when called outside a scope, and starts no clock', () => {
    vi.useFakeTimers();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});

    useNow();

    expect(warn).toHaveBeenCalledWith(
      expect.stringContaining('outside a component or effectScope'),
    );
    expect(vi.getTimerCount()).toBe(0);
  });
});
