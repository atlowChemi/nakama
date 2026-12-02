import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

type ThemeModule = typeof import('./theme');

const root = document.documentElement;
let media: MediaQueryList;
let theme: ThemeModule;

beforeEach(async () => {
  // A real (happy-dom) media query list, pinned to light, whose change events the tests dispatch.
  media = window.matchMedia('(prefers-color-scheme: dark)');
  vi.spyOn(media, 'matches', 'get').mockReturnValue(false);
  vi.spyOn(window, 'matchMedia').mockReturnValue(media);
  // The theme state lives at module level, so each test gets a fresh copy.
  vi.resetModules();
  theme = await import('./theme');
});

afterEach(() => {
  root.removeAttribute('data-theme');
  vi.restoreAllMocks();
});

describe('applyTheme', () => {
  it('sets data-theme for a fixed choice and removes it for system', () => {
    theme.applyTheme('dark');
    expect(root.dataset['theme']).toBe('dark');
    theme.applyTheme('light');
    expect(root.dataset['theme']).toBe('light');
    theme.applyTheme('system');
    expect(root.hasAttribute('data-theme')).toBe(false);
  });
});

describe('useTheme', () => {
  it('follows the Mac for system and reports the theme shown', () => {
    const { choice, system, theme: shown, setTheme } = theme.useTheme();
    expect(choice.value).toBe('system');
    expect(system.value).toBe('light');
    expect(shown.value).toBe('light');

    media.dispatchEvent(new MediaQueryListEvent('change', { matches: true }));
    expect(system.value).toBe('dark');
    expect(shown.value).toBe('dark');

    setTheme('light');
    expect(choice.value).toBe('light');
    expect(shown.value).toBe('light');
    expect(root.dataset['theme']).toBe('light');
  });

  it('shares one theme between callers, and reading it changes nothing', () => {
    theme.setTheme('dark');
    const first = theme.useTheme();
    const second = theme.useTheme();

    expect(root.dataset['theme']).toBe('dark');
    expect(second.choice.value).toBe('dark');

    first.setTheme('light');
    expect(second.choice.value).toBe('light');
    expect(second.theme.value).toBe('light');
  });

  it('watches the Mac’s appearance only once', () => {
    theme.useTheme();
    theme.useTheme();
    expect(window.matchMedia).toHaveBeenCalledTimes(1);
  });
});
