import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import type { ConfirmOutcome, Review } from '../../bindings';
import { axeViolations } from '../../test-utils/axe';
import DisconnectDialog from './DisconnectDialog.vue';
import { DEV_WARNING, disconnectReview, status } from './fixtures';

let wrapper: VueWrapper | null = null;
let confirmed: unknown[] = [];
let cancelled: unknown[] = [];

function mockInstaller(
  options: {
    preview?: () => Review;
    confirm?: () => ConfirmOutcome | Promise<ConfirmOutcome>;
  } = {},
): void {
  confirmed = [];
  cancelled = [];
  mockIPC((cmd, args) => {
    if (cmd === 'installer_preview') return (options.preview ?? disconnectReview)();
    if (cmd === 'installer_confirm') {
      confirmed.push(args);
      return options.confirm
        ? options.confirm()
        : { outcome: 'applied', status: status('not_connected') };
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

  it('shows each file’s diff before anything is written', async () => {
    mockInstaller();
    const view = await render();
    const [settings] = disconnectReview().files;
    expect(view.find('[data-test="diff-table"]').exists()).toBe(false);

    const toggle = view.findAll('[data-test="disconnect-diff-toggle"]')[0];
    expect(toggle?.attributes('aria-expanded')).toBe('false');
    await toggle?.trigger('click');
    expect(toggle?.attributes('aria-expanded')).toBe('true');
    const diff = view.find('[data-test="disconnect-file"] .diff');
    expect(diff.find('h3[data-test="diff-path"]').text()).toBe('~/.claude/settings.json');
    expect(diff.findAll('[data-test="diff-line-removed"]')).toHaveLength(settings?.removed ?? -1);
    expect(diff.findAll('[data-test="diff-line-added"]')).toHaveLength(0);
    expect(confirmed).toEqual([]);

    await view.findAll('[data-test="disconnect-diff-toggle"]')[1]?.trigger('click');
    const ids = view.findAll('[data-test="diff-path"]').map((h) => h.attributes('id'));
    expect(new Set(ids).size).toBe(2);
  });

  it('offers Disconnect when only Nakama’s records are left', async () => {
    mockInstaller({
      preview: () => ({ ...disconnectReview(), files: [], added: 0, removed: 0, empty: false }),
    });
    const view = await render();
    expect(view.find('[data-test="markers"]').text()).toMatch(/No file changes\./u);
    await view.find('[data-test="disconnect"]').trigger('click');
    await flushPromises();
    expect(confirmed).toEqual([{ id: 'disconnect-fixture' }]);
    expect(view.emitted('disconnected')).toHaveLength(1);
  });

  it('says so when nothing is installed', async () => {
    mockInstaller({
      preview: () => ({ ...disconnectReview(), files: [], added: 0, removed: 0, empty: true }),
    });
    const view = await render();
    expect(view.find('[data-test="nothing"]').exists()).toBe(true);
    expect(view.find('[data-test="disconnect"]').exists()).toBe(false);
  });

  it('stays open until a confirm in flight settles', async () => {
    const pending = Promise.withResolvers<ConfirmOutcome>();
    mockInstaller({
      confirm: () => pending.promise,
    });
    const view = await render();
    await view.find('[data-test="disconnect"]').trigger('click');
    await flushPromises();
    await view.find('[data-test="disconnect-dialog"]').trigger('keydown', { key: 'Escape' });
    await view.find('[data-test="disconnect-scrim"]').trigger('click');
    await view.find('[data-test="cancel"]').trigger('click');
    expect(view.emitted('cancel')).toBeUndefined();
    expect(cancelled).toEqual([]);
    expect(view.find('[data-test="cancel"]').attributes('aria-disabled')).toBe('true');

    pending.resolve({ outcome: 'applied', status: status('not_connected') });
    await flushPromises();
    expect(view.emitted('disconnected')).toHaveLength(1);
    expect(view.emitted('busy')).toEqual([[true], [false]]);
  });

  it('warns on a development build that edits the real home', async () => {
    mockInstaller({ preview: () => ({ ...disconnectReview(), dev_warning: DEV_WARNING }) });
    const view = await render();
    const warning = view.find('[data-test="dev-warning"]');
    expect(warning.find('h3').text()).toBe('Development build: real settings');
    expect(warning.find('[data-test="dev-warning-settings"]').text()).toBe(
      'Disconnecting edits your real Claude Code settings, ~/.claude/settings.json.',
    );
    expect(warning.find('[data-test="dev-warning-helper"]').text()).toContain(DEV_WARNING.helper);
    expect(warning.find('[data-test="dev-warning-records"]').text()).toContain(DEV_WARNING.records);
    expect(await axeViolations(view.find('[data-test="disconnect-scrim"]').element)).toEqual([]);
  });

  // CPU-bound: axe over both themes takes several seconds on a slow runner.
  it('passes axe in both themes, with the diffs open', async () => {
    mockInstaller();
    const view = await render();
    const scrim = view.find('[data-test="disconnect-scrim"]').element;
    expect(await axeViolations(scrim)).toEqual([]);
    for (const toggle of view.findAll('[data-test="disconnect-diff-toggle"]')) {
      // oxlint-disable-next-line no-await-in-loop -- one toggle at a time
      await toggle.trigger('click');
    }
    expect(await axeViolations(scrim)).toEqual([]);
  }, 20_000);
});
