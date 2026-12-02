import { AXE_TIMEOUT_MS, axeViolations } from '@nakama/ui/test-utils/axe';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import { type ConfirmOutcome, type ConnectionStatus, events } from './bindings';
import { CONNECTED_NOTICE } from './navigation';
import { connectReview, disconnectReview, status } from './screens/connect/fixtures';
import { mountApp } from './test-utils/app';

let wrapper: VueWrapper | null = null;
let cancelled: unknown[] = [];
let confirm: () => ConfirmOutcome | Promise<ConfirmOutcome> = () => ({
  outcome: 'applied',
  status: status('connected'),
});

function mockBackend(state: () => ConnectionStatus): void {
  cancelled = [];
  mockIPC(
    (cmd, args) => {
      switch (cmd) {
        case 'installer_cancel':
          cancelled.push(args);
          return null;
        case 'list_pinned_projects':
          return [];
        case 'list_sessions':
          return [];
        case 'installer_status':
          return state();
        case 'installer_preview':
          return typeof args === 'object' && 'action' in args && args.action === 'disconnect'
            ? disconnectReview()
            : connectReview();
        case 'installer_confirm':
          return confirm();
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

async function render(): Promise<VueWrapper> {
  ({ wrapper } = await mountApp());
  return wrapper;
}

describe('App', () => {
  afterEach(() => {
    confirm = () => ({ outcome: 'applied', status: status('connected') });
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
  });

  it('shows Home, with the Projects section, as its main view', async () => {
    mockBackend(() => status('connected'));
    const view = await render();

    expect(view.find('main h1').text()).toBe('Home');
    expect(view.find('#projects-heading').text()).toBe('Projects');
    expect(view.find('[data-test="connect-claude-code"]').exists()).toBe(false);
  });

  it(
    'offers Connect on Home when nothing is connected, and opens the review',
    async () => {
      mockBackend(() => status('not_connected'));
      const view = await render();

      expect(view.find('[data-test="projects-empty"]').text()).toContain('Nothing connected');
      expect(await axeViolations(document.body)).toEqual([]);
      await view.find('[data-test="connect-claude-code"]').trigger('click');
      await flushPromises();
      expect(view.find('main h1').text()).toBe('Connect Claude Code');
    },
    AXE_TIMEOUT_MS,
  );

  it('returns Home connected after Connect', async () => {
    mockBackend(() => status('not_connected'));
    const view = await render();
    await view.find('[data-test="connect-claude-code"]').trigger('click');
    await flushPromises();

    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    expect(view.find('main h1').text()).toBe('Home');
    expect(view.find('[data-test="home-notice"]').text()).toContain(CONNECTED_NOTICE);
    expect(view.find('[data-test="connect-claude-code"]').exists()).toBe(false);
  });

  it('opens the review or the Disconnect confirmation from the app menu', async () => {
    mockBackend(() => status('connected'));
    const view = await render();

    await events.connectionMenuPicked.emit({ action: 'disconnect' });
    await flushPromises();
    expect(document.querySelector('[data-test="disconnect-dialog"]')).not.toBeNull();
    expect(view.find('.shell').attributes('inert')).toBeDefined();
    await view.find('[data-test="cancel"]').trigger('click');
    expect(document.querySelector('[data-test="disconnect-dialog"]')).toBeNull();

    await events.connectionMenuPicked.emit({ action: 'connect' });
    await flushPromises();
    expect(view.find('main h1').text()).toBe('Connect Claude Code');
  });

  it('closes the Connect review, dropping its preview, before opening Disconnect', async () => {
    mockBackend(() => status('not_connected'));
    const view = await render();
    await view.find('[data-test="connect-claude-code"]').trigger('click');
    await flushPromises();
    expect(view.find('main h1').text()).toBe('Connect Claude Code');

    await events.connectionMenuPicked.emit({ action: 'disconnect' });
    await flushPromises();
    expect(view.find('main h1').text()).toBe('Home');
    expect(cancelled).toEqual([{ id: 'connect-fixture' }]);
    expect(document.querySelector('[data-test="disconnect-dialog"]')).not.toBeNull();
  });

  it('ignores the app menu while a confirm runs', async () => {
    const pending = Promise.withResolvers<ConfirmOutcome>();
    confirm = () => pending.promise;
    mockBackend(() => status('not_connected'));
    const view = await render();
    await view.find('[data-test="connect-claude-code"]').trigger('click');
    await flushPromises();
    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();

    await events.connectionMenuPicked.emit({ action: 'disconnect' });
    await flushPromises();
    expect(document.querySelector('[data-test="disconnect-dialog"]')).toBeNull();
    expect(view.find('main h1').text()).toBe('Connect Claude Code');
    expect(cancelled).toEqual([]);

    pending.resolve({ outcome: 'applied', status: status('connected') });
    await flushPromises();
    expect(view.find('main h1').text()).toBe('Home');
  });

  it('gives focus back to what opened the Disconnect confirmation', async () => {
    mockBackend(() => status('not_connected'));
    const view = await render();
    const opener = view.find('[data-test="connect-claude-code"]').element;
    if (!(opener instanceof HTMLButtonElement)) throw new Error('Connect is a button');
    opener.focus();

    await events.connectionMenuPicked.emit({ action: 'disconnect' });
    await flushPromises();
    await view.find('[data-test="disconnect-dialog"] [data-test="cancel"]').trigger('click');
    await flushPromises();
    expect(document.activeElement).toBe(opener);
  });
});
