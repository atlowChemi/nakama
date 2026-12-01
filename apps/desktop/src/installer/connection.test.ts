import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { effectScope } from 'vue';

import { events } from '../bindings';
import { status } from '../screens/connect/fixtures';
import { connectionFrom, toInstallerError, useConnection } from './connection';

describe('connection', () => {
  afterEach(() => {
    clearMocks();
  });

  it('maps the installer state to Home’s view', () => {
    expect(connectionFrom(null)).toBe('unknown');
    expect(connectionFrom(status('not_connected'))).toBe('none');
    expect(connectionFrom(status('connected'))).toBe('connected');
    expect(connectionFrom(status('needs_repair'))).toBe('attention');
    expect(connectionFrom({ ...status('error'), message: 'unreadable' })).toBe('unknown');
  });

  it('calls a connected Claude Code whose sessions send nothing quiet (Q40)', () => {
    const quiet = { state: 'not_reporting', message: 'Run /doctor.' } as const;
    expect(connectionFrom({ ...status('connected'), reporting: quiet })).toBe('quiet');
    // Out-of-date entries come first: their fix is Nakama's.
    expect(connectionFrom({ ...status('needs_repair'), reporting: quiet })).toBe('attention');
    expect(
      connectionFrom({ ...status('connected'), reporting: { state: 'reporting', message: null } }),
    ).toBe('connected');
  });

  it('turns any rejection into an installer error', () => {
    expect(toInstallerError({ kind: 'io', message: 'nope', path: null })).toEqual({
      kind: 'io',
      message: 'nope',
      path: null,
    });
    expect(toInstallerError('no backend')).toEqual({
      kind: 'other',
      message: 'no backend',
      path: null,
    });
  });

  it('reads the status, then follows connection_changed until its scope ends', async () => {
    mockIPC((cmd) => (cmd === 'installer_status' ? status('not_connected') : undefined), {
      shouldMockEvents: true,
    });
    const scope = effectScope();
    const connection = scope.run(() => useConnection());
    if (!connection) throw new Error('no connection');
    await flushPromises();
    expect(connection.connection.value).toBe('none');

    await events.connectionChanged.emit({ status: status('connected') });
    await flushPromises();
    expect(connection.connection.value).toBe('connected');

    scope.stop();
    await events.connectionChanged.emit({ status: status('not_connected') });
    await flushPromises();
    expect(connection.connection.value).toBe('connected');
  });
});
