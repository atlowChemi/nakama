import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import { type Destination, events } from '../bindings';
import { connectReview, status } from '../screens/connect/fixtures';
import { mountApp } from '../test-utils/app';

let wrapper: VueWrapper | null = null;

/** A backend holding `waiting` until the page takes it, once. */
function mockBackend(waiting: Destination[]): { taken: () => number } {
  let taken = 0;
  mockIPC(
    (cmd) => {
      switch (cmd) {
        case 'take_destination':
          taken += 1;
          return waiting.shift() ?? null;
        case 'list_sessions':
          return [];
        case 'installer_status':
          return status('connected');
        case 'installer_preview':
          return connectReview();
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
  return { taken: () => taken };
}

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  clearMocks();
});

describe('opening the window from the popover', () => {
  it('opens the session waiting when the window starts', async () => {
    const backend = mockBackend([
      { kind: 'session', session: { source: 'claude-code', id: 'a/b' } },
    ]);
    const mounted = await mountApp('/');
    ({ wrapper } = mounted);
    await flushPromises();
    expect(mounted.router.currentRoute.value.fullPath).toBe('/agents/claude-code/a%2Fb');
    expect(backend.taken()).toBeGreaterThanOrEqual(1);
  });

  it('opens what the popover asks for while the window runs', async () => {
    const waiting: Destination[] = [];
    mockBackend(waiting);
    const mounted = await mountApp('/');
    ({ wrapper } = mounted);
    waiting.push({ kind: 'session', session: { source: 'claude-code', id: 's1' } });
    await events.destinationRequested.emit(null);
    await flushPromises();
    expect(mounted.router.currentRoute.value.name).toBe('session');
    expect(mounted.router.currentRoute.value.params).toEqual({ source: 'claude-code', id: 's1' });

    waiting.push({ kind: 'connect' });
    await events.destinationRequested.emit(null);
    await flushPromises();
    expect(mounted.router.currentRoute.value.name).toBe('connect');
  });

  it('does nothing when nothing is waiting', async () => {
    mockBackend([]);
    const mounted = await mountApp('/settings');
    ({ wrapper } = mounted);
    await events.destinationRequested.emit(null);
    await flushPromises();
    expect(mounted.router.currentRoute.value.name).toBe('settings');
  });
});
