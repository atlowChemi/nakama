import { afterEach, describe, expect, it, vi } from 'vitest';
import { effectScope } from 'vue';

import { applyTheme, useTheme } from './theme';

const root = document.documentElement;

afterEach(() => {
  root.removeAttribute('data-theme');
  vi.restoreAllMocks();
});

describe('applyTheme', () => {
  it('sets data-theme for a fixed choice and removes it for system', () => {
    applyTheme('dark');
    expect(root.dataset['theme']).toBe('dark');
    applyTheme('light');
    expect(root.dataset['theme']).toBe('light');
    applyTheme('system');
    expect(root.hasAttribute('data-theme')).toBe(false);
  });
});

describe('useTheme', () => {
  it('follows the Mac for system and reports the theme shown', () => {
    let listener: ((event: MediaQueryListEvent) => void) | undefined;
    const media = {
      matches: false,
      addEventListener: (_: string, fn: (event: MediaQueryListEvent) => void) => {
        listener = fn;
      },
      removeEventListener:
        vi.fn<(type: string, fn: (event: MediaQueryListEvent) => void) => void>(),
    };
    vi.spyOn(window, 'matchMedia').mockReturnValue(media as unknown as MediaQueryList);

    const scope = effectScope();
    const theme = scope.run(() => useTheme())!;
    expect(theme.system.value).toBe('light');
    expect(theme.theme.value).toBe('light');

    listener?.({ matches: true } as MediaQueryListEvent);
    expect(theme.system.value).toBe('dark');
    expect(theme.theme.value).toBe('dark');

    theme.setTheme('light');
    expect(theme.choice.value).toBe('light');
    expect(theme.theme.value).toBe('light');
    expect(root.dataset['theme']).toBe('light');

    scope.stop();
    expect(media.removeEventListener).toHaveBeenCalled();
  });
});
