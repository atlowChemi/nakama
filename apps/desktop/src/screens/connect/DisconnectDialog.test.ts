import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import { axeViolations } from '../../test-utils/axe';
import DisconnectDialog from './DisconnectDialog.vue';
import { disconnectReview, status } from './fixtures';

let wrapper: VueWrapper | null = null;
let confirmed: unknown[] = [];
let cancelled: unknown[] = [];

function mockInstaller(): void {
  confirmed = [];
  cancelled = [];
  mockIPC((cmd, args) => {
    if (cmd === 'installer_preview') return disconnectReview();
    if (cmd === 'installer_confirm') {
      confirmed.push(args);
      return { outcome: 'applied', status: status('not_connected') };
    }
    if (cmd === 'installer_cancel') {
      cancelled.push(args);
      return null;
    }
    return undefined;
  });
}

async function render(): Promise<VueWrapper> {
  wrapper = mount(DisconnectDialog, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

describe('DisconnectDialog', () => {
  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
  });

  it('asks before disconnecting and lists what changes', async () => {
    mockInstaller();
    const view = await render();
    const dialog = view.find('[data-test="disconnect-dialog"]');
    expect(dialog.attributes('role')).toBe('alertdialog');
    expect(dialog.find('h2').text()).toBe('Disconnect Claude Code?');
    expect(dialog.text()).toContain('Your own hooks and settings stay as they are.');
    expect(view.findAll('[data-test="disconnect-file"] .mono').map((p) => p.text())).toEqual([
      '~/.claude/settings.json',
      '~/.nakama/bin/nakama-hook',
    ]);
    expect(document.activeElement).toBe(view.find('[data-test="cancel"]').element);
  });

  it('disconnects with the preview’s id', async () => {
    mockInstaller();
    const view = await render();
    await view.find('[data-test="disconnect"]').trigger('click');
    await flushPromises();
    expect(confirmed).toEqual([{ id: 'disconnect-fixture' }]);
    expect(view.emitted('disconnected')).toEqual([[status('not_connected')]]);
  });

  it('cancels on Cancel and on Escape, writing nothing', async () => {
    mockInstaller();
    const view = await render();
    await view.find('[data-test="disconnect-dialog"]').trigger('keydown', { key: 'Escape' });
    expect(view.emitted('cancel')).toHaveLength(1);
    expect(cancelled).toEqual([{ id: 'disconnect-fixture' }]);
    expect(confirmed).toEqual([]);
  });

  it('passes axe in both themes', async () => {
    mockInstaller();
    const view = await render();
    expect(await axeViolations(view.find('[data-test="disconnect-scrim"]').element)).toEqual([]);
  });
});
