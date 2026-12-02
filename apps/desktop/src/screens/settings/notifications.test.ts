import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import type { NotificationPermission } from '../../bindings';
import { notificationsView } from './notifications';
import NotificationsSetting from './NotificationsSetting.vue';

let wrapper: VueWrapper | null = null;

/** A backend whose permission is `permission`, and `afterRequest` once requested. */
function mockBackend(
  permission: NotificationPermission,
  afterRequest: NotificationPermission = permission,
): string[] {
  const calls: string[] = [];
  let current = permission;
  mockIPC((cmd) => {
    calls.push(cmd);
    switch (cmd) {
      case 'notifications_status':
        return current;
      case 'notifications_request':
        current = afterRequest;
        return current;
      default:
        return null;
    }
  });
  return calls;
}

async function render(): Promise<VueWrapper> {
  wrapper = mount(NotificationsSetting, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

function text(view: VueWrapper): string {
  return view.find('[data-test="notifications-text"]').text();
}

describe('Settings › Notifications', () => {
  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
  });

  it('offers to turn notifications on before macOS was asked', async () => {
    const calls = mockBackend('not_determined', 'allowed');
    const view = await render();
    expect(text(view)).toBe('Get a notification when a session starts waiting on you.');

    await view.find('[data-test="notifications-request"]').trigger('click');
    await flushPromises();
    expect(calls).toContain('notifications_request');
    expect(text(view)).toMatch(/^On\./);
    expect(view.find('[data-test="notifications-settings"]').exists()).toBe(true);
  });

  it('points to System Settings when a request leaves notifications off', async () => {
    // SHL-P1: macOS answered without its dialog, and the status stayed as it was.
    const calls = mockBackend('not_determined');
    const view = await render();
    await view.find('[data-test="notifications-request"]').trigger('click');
    await flushPromises();
    expect(text(view)).toBe(
      'macOS did not turn notifications on. Allow Nakama in System Settings › Notifications.',
    );
    await view.find('[data-test="notifications-settings"]').trigger('click');
    await flushPromises();
    expect(calls).toContain('notifications_open_settings');
  });

  it('says when notifications are off, and reads the permission again on focus', async () => {
    const calls = mockBackend('denied');
    const view = await render();
    expect(text(view)).toBe(
      'Off. Notifications for Nakama are turned off in System Settings › Notifications.',
    );
    expect(view.find('[data-test="notifications-settings"]').text()).toBe('Open System Settings');

    window.dispatchEvent(new Event('focus'));
    await flushPromises();
    expect(calls.filter((cmd) => cmd === 'notifications_status')).toHaveLength(2);
  });

  it('asks once while a request is running', async () => {
    const pending: { answer?: (permission: NotificationPermission) => void } = {};
    const calls: string[] = [];
    mockIPC((cmd) => {
      calls.push(cmd);
      if (cmd === 'notifications_status') return 'not_determined';
      if (cmd === 'notifications_request') {
        return new Promise<NotificationPermission>((resolve) => {
          pending.answer = resolve;
        });
      }
      return null;
    });
    const view = await render();
    const button = view.find('[data-test="notifications-request"]');
    await button.trigger('click');
    await button.trigger('click');
    await flushPromises();
    expect(calls.filter((cmd) => cmd === 'notifications_request')).toHaveLength(1);
    expect(button.attributes('aria-disabled')).toBe('true');
    pending.answer?.('allowed');
    await flushPromises();
    expect(text(view)).toMatch(/^On\./);
  });

  it('keeps its text when System Settings cannot be opened', async () => {
    mockIPC((cmd) => {
      if (cmd === 'notifications_status') return 'denied';
      if (cmd === 'notifications_open_settings') throw new Error('no');
      return null;
    });
    const view = await render();
    await view.find('[data-test="notifications-settings"]').trigger('click');
    await flushPromises();
    expect(text(view)).toMatch(/^Off\./);
  });

  it('explains a build without the app bundle, with no button', async () => {
    mockBackend('unavailable');
    const view = await render();
    expect(text(view)).toMatch(/^Notifications work only in the app bundle\./);
    expect(view.find('button').exists()).toBe(false);
  });

  it('has a view for every permission', () => {
    expect(notificationsView(null).action).toBeNull();
    expect(notificationsView('allowed').action?.kind).toBe('settings');
    expect(notificationsView('denied', true).text).toMatch(/^macOS did not/);
    expect(notificationsView('not_determined').action?.kind).toBe('request');
    expect(notificationsView('not_determined', true).action?.kind).toBe('settings');
  });

  it(
    'has no accessibility violations',
    async () => {
      mockBackend('not_determined');
      const view = await render();
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );
});
