import { afterEach, describe, expect, it } from 'vitest';
import { createMemoryHistory } from 'vue-router';

import type { SessionKey } from '../bindings';
import { sessionHref } from '../screens/home/projects';
import { createAppRouter, sessionPath, startRoute } from './router';
import { STORAGE_KEYS } from './storage';

describe('routes', () => {
  afterEach(() => {
    localStorage.clear();
  });

  it('opens the session Home links to', async () => {
    const key: SessionKey = { source: 'claude-code', id: 'a b/c' };
    expect(`#${sessionPath(key.source, key.id)}`).toBe(sessionHref(key));

    const router = createAppRouter(createMemoryHistory());
    await router.push(sessionPath(key.source, key.id));
    expect(router.currentRoute.value.name).toBe('session');
    expect(router.currentRoute.value.params).toEqual({ source: 'claude-code', id: 'a b/c' });
    expect(router.currentRoute.value.meta.section).toBe('agents');
  });

  it('starts on the route the window opened on, else the last screen, else Home', () => {
    expect(startRoute('')).toBeNull();
    localStorage.setItem(STORAGE_KEYS.lastScreen, '/usage');
    expect(startRoute('')).toBe('/usage');
    expect(startRoute('#/')).toBe('/usage');
    expect(startRoute('#/stats')).toBe('/stats');
  });

  it('ignores a saved value that is not a route', () => {
    localStorage.setItem(STORAGE_KEYS.lastScreen, 'https://example.com/');
    expect(startRoute('')).toBeNull();
  });
});
