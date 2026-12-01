import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import type { ConfirmOutcome, InstallerError, Review } from '../../bindings';
import { axeViolations, rootElement } from '../../test-utils/axe';
import ConnectScreen from './ConnectScreen.vue';
import { connectReview, DEV_WARNING, status } from './fixtures';
import { BLOCKED_HINT, BLOCKED_TITLE, countsText, TEMPORARY_HINT, TEMPORARY_TITLE } from './review';

interface Calls {
  preview: unknown[];
  confirm: unknown[];
  cancel: unknown[];
}

let wrapper: VueWrapper | null = null;

/** Mocks the installer commands; returns the arguments each was called with. */
function mockInstaller(
  options: {
    preview?: () => Review | Promise<Review>;
    confirm?: () => ConfirmOutcome | Promise<ConfirmOutcome>;
    previewError?: InstallerError;
  } = {},
): Calls {
  const calls: Calls = { preview: [], confirm: [], cancel: [] };
  mockIPC((cmd, args) => {
    switch (cmd) {
      case 'installer_preview':
        calls.preview.push(args);
        if (options.previewError) {
          // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
          throw options.previewError;
        }
        return (options.preview ?? connectReview)();
      case 'installer_confirm':
        calls.confirm.push(args);
        return (options.confirm ?? (() => ({ outcome: 'applied', status: status('connected') })))();
      case 'installer_cancel':
        calls.cancel.push(args);
        return null;
      default:
        return undefined;
    }
  });
  return calls;
}

async function render(): Promise<VueWrapper> {
  wrapper = mount(ConnectScreen, { attachTo: document.body });
  await flushPromises();
  return wrapper;
}

describe('ConnectScreen', () => {
  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    clearMocks();
  });

  it('previews Connect and shows the header, total and guarantees', async () => {
    const calls = mockInstaller();
    const view = await render();
    const review = connectReview();

    expect(calls.preview).toEqual([{ action: 'connect' }]);
    expect(view.find('h1').text()).toBe('Connect Claude Code');
    expect(view.text()).toContain('Nothing is written until you confirm.');
    expect(view.find('[data-test="total"] [aria-hidden="true"]').text()).toBe(
      `2 files · ${countsText(review.added, review.removed)}`,
    );
    expect(view.findAll('.connect-guarantees li').map((li) => li.text())).toEqual([
      'Every file is backed up before it is written',
      'Disconnect removes exactly these lines',
      'Open sessions report from their next event',
    ]);
  });

  it('lists the changed files with what they are for and their counts', async () => {
    mockInstaller();
    const view = await render();

    const files = view.findAll('[data-test="file"]').map((file) => ({
      path: file.find('[data-test="file-path"]').text(),
      purpose: file.find('[data-test="file-purpose"]').text(),
      counts: file.find('[data-test="file-counts"] [aria-hidden="true"]').text(),
      current: file.attributes('aria-current') ?? null,
    }));
    const [guard, settings] = connectReview().files;
    expect(files).toEqual([
      {
        path: '~/.nakama/bin/nakama-hook',
        purpose: 'New file · Guard script',
        counts: `+${guard?.added} −0`,
        current: 'true',
      },
      {
        path: '~/.claude/settings.json',
        purpose: 'Hooks',
        counts: `+${settings?.added} −0`,
        current: null,
      },
    ]);
  });

  it('shows the selected file’s diff, folded, with line numbers and notes', async () => {
    mockInstaller();
    const view = await render();
    const settings = connectReview().files[1];
    if (!settings) throw new Error('the fixture has settings.json');

    expect(view.find('[data-test="diff-path"]').text()).toBe('~/.nakama/bin/nakama-hook');
    expect(view.find('[data-test="diff-backup"]').text()).toBe('New file');

    await view.findAll('[data-test="file"]')[1]?.trigger('click');
    expect(view.findAll('[data-test="file"]')[1]?.attributes('aria-current')).toBe('true');
    expect(view.find('[data-test="diff-path"]').text()).toBe('~/.claude/settings.json');
    expect(view.find('[data-test="diff-backup"]').text()).toBe(
      'Backed up to ~/.claude/settings.json.nakama-backup before writing',
    );

    const folds = view.findAll('[data-test="diff-fold"] button').map((b) => b.text());
    const expected = settings.rows
      .filter((row) => row.type === 'folded')
      .map((row) => `${row.lines.length} unchanged lines`);
    expect(folds).toEqual(expected);
    expect(view.findAll('[data-test="diff-line-added"]')).toHaveLength(settings.added);
    expect(view.findAll('[data-test="diff-line-removed"]')).toHaveLength(0);

    const firstAdded = view.find('[data-test="diff-line-added"]');
    // textContent, not text(): text() trims the line's indentation.
    const cells = firstAdded.findAll('td').map((td) => td.element.textContent);
    const line = settings.rows.find((row) => row.type === 'line' && row.line.kind === 'added');
    if (line?.type !== 'line') throw new Error('the fixture adds a line');
    expect(cells).toEqual(['', String(line.line.new_line), '+Added', line.line.text]);

    expect(view.find('[data-test="diff-note"]').text()).toMatch(
      /^Hooks: every Claude Code session reports its status to Nakama\. Your own hooks stay as they are\./u,
    );
  });

  it('unfolds unchanged lines on request', async () => {
    mockInstaller();
    const view = await render();
    await view.findAll('[data-test="file"]')[1]?.trigger('click');
    const before = view.findAll('[data-test="diff-line-unchanged"]').length;
    const fold = view.find('[data-test="diff-fold"] button');
    expect(fold.attributes('aria-expanded')).toBe('false');
    const count = Number.parseInt(fold.text(), 10);

    await fold.trigger('click');
    expect(view.find('[data-test="diff-fold"] button').attributes('aria-expanded')).toBe('true');
    expect(view.findAll('[data-test="diff-line-unchanged"]')).toHaveLength(before + count);
  });

  it('labels the diff table for screen readers', async () => {
    mockInstaller();
    const view = await render();
    const table = view.find('[data-test="diff-table"]');
    expect(table.find('caption').text()).toMatch(
      /^Changes to ~\/\.nakama\/bin\/nakama-hook: \d+ lines added\./u,
    );
    expect(table.findAll('thead th').map((th) => th.text())).toEqual([
      'Line before',
      'Line after',
      'Change',
      'Text',
    ]);
  });

  it('connects with the preview’s id and reports the new status', async () => {
    const calls = mockInstaller();
    const view = await render();

    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();

    expect(calls.confirm).toEqual([{ id: 'connect-fixture' }]);
    expect(view.emitted('connected')).toEqual([[status('connected')]]);
    view.unmount();
    wrapper = null;
    expect(calls.cancel).toEqual([]);
  });

  it('shows the new preview when a file changed since', async () => {
    const changed = { ...connectReview(), id: 'connect-2' };
    let confirms = 0;
    const calls = mockInstaller({
      confirm: () => {
        confirms += 1;
        return confirms === 1
          ? { outcome: 'changed', review: changed }
          : { outcome: 'applied', status: status('connected') };
      },
    });
    const view = await render();

    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    expect(view.find('[data-test="changed"]').text()).toMatch(/nothing was written/u);
    expect(view.emitted('connected')).toBeUndefined();

    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    expect(calls.confirm).toEqual([{ id: 'connect-fixture' }, { id: 'connect-2' }]);
    expect(view.emitted('connected')).toHaveLength(1);
  });

  it('cancels the preview when the user leaves', async () => {
    const calls = mockInstaller();
    const view = await render();
    await view.find('[data-test="cancel"]').trigger('click');
    expect(calls.cancel).toEqual([{ id: 'connect-fixture' }]);
    expect(view.emitted('cancel')).toHaveLength(1);
  });

  it('says why a preview failed, and offers to try again', async () => {
    const calls = mockInstaller({
      previewError: {
        kind: 'not_strict_json',
        message: '~/.claude/settings.json is not plain JSON (line 1, column 3): remove comments',
        path: '~/.claude/settings.json',
      },
    });
    const view = await render();
    expect(view.find('[data-test="error"]').text()).toContain('is not plain JSON');
    expect(view.find('[data-test="connect"]').attributes('disabled')).toBeDefined();
    await view.find('[data-test="error"] button').trigger('click');
    await flushPromises();
    expect(calls.preview).toHaveLength(2);
  });

  it('blocks Connect when Claude Code would not run Nakama’s hooks', async () => {
    const message =
      'Claude Code is managed: ~/Library/Application Support/ClaudeCode/managed-settings.json sets allowManagedHooksOnly, so only hooks your organization deploys run. Nakama’s hooks would not run, so nothing was connected.';
    const calls = mockInstaller({
      previewError: {
        kind: 'hooks_blocked',
        message,
        path: '~/Library/Application Support/ClaudeCode/managed-settings.json',
      },
    });
    const view = await render();
    const error = view.find('[data-test="error"]');
    expect(error.find('[data-test="blocked"]').text()).toBe(BLOCKED_TITLE);
    expect(error.text()).toContain(message);
    expect(error.text()).toContain(BLOCKED_HINT);
    const connect = view.find('[data-test="connect"]');
    expect(connect.attributes('disabled')).toBeDefined();
    await connect.trigger('click');
    await flushPromises();
    expect(calls.confirm).toEqual([]);
    expect(await axeViolations(rootElement(view))).toEqual([]);

    const check = error.find('button');
    expect(check.text()).toBe('Check again');
    await check.trigger('click');
    await flushPromises();
    expect(calls.preview).toHaveLength(2);
  });

  it('refuses to connect from a temporary location, with no retry', async () => {
    const calls = mockInstaller({
      previewError: {
        kind: 'temporary_location',
        message:
          'Nakama is running from a temporary location (/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama); move it to Applications first, then connect from there',
        path: '/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama',
      },
    });
    const view = await render();
    const error = view.find('[data-test="error"]');
    expect(error.find('[data-test="temporary"]').text()).toBe(TEMPORARY_TITLE);
    expect(error.text()).toContain('move it to Applications first');
    expect(error.text()).toContain(TEMPORARY_HINT);
    expect(error.find('button').exists()).toBe(false);
    const connect = view.find('[data-test="connect"]');
    expect(connect.attributes('disabled')).toBeDefined();
    await connect.trigger('click');
    await flushPromises();
    expect(calls.confirm).toEqual([]);
    expect(await axeViolations(rootElement(view))).toEqual([]);
  });

  it('says so when there is nothing to change', async () => {
    mockInstaller({
      preview: () => ({ ...connectReview(), files: [], added: 0, removed: 0, empty: true }),
    });
    const view = await render();
    expect(view.find('[data-test="nothing"]').exists()).toBe(true);
    expect(view.find('[data-test="connect"]').exists()).toBe(false);
    expect(view.find('[data-test="cancel"]').text()).toBe('Close');
  });

  it('offers Connect when only Nakama’s records change, not the files', async () => {
    const calls = mockInstaller({
      preview: () => ({ ...connectReview(), files: [], added: 0, removed: 0, empty: false }),
    });
    const view = await render();
    expect(view.find('[data-test="markers"]').text()).toMatch(/No file changes\./u);
    expect(view.find('[data-test="nothing"]').exists()).toBe(false);
    await view.find('[data-test="connect"]').trigger('click');
    await flushPromises();
    expect(calls.confirm).toEqual([{ id: 'connect-fixture' }]);
    expect(view.emitted('connected')).toHaveLength(1);
  });

  it('stays open, with focus kept, until a confirm in flight settles', async () => {
    const pending = Promise.withResolvers<ConfirmOutcome>();
    const calls = mockInstaller({
      confirm: () => pending.promise,
    });
    const view = await render();
    const connect = view.find('[data-test="connect"]');
    if (!(connect.element instanceof HTMLButtonElement)) throw new Error('Connect is a button');
    connect.element.focus();
    await connect.trigger('click');
    await flushPromises();
    expect(view.emitted('busy')).toEqual([[true]]);
    expect(connect.attributes('aria-disabled')).toBe('true');
    expect(connect.attributes('disabled')).toBeUndefined();
    expect(document.activeElement).toBe(connect.element);
    expect(view.find('[data-test="live"]').text()).toBe('Connecting…');

    await view.find('[data-test="cancel"]').trigger('click');
    await view.find('.connect').trigger('keydown', { key: 'Escape' });
    expect(view.emitted('cancel')).toBeUndefined();
    expect(calls.cancel).toEqual([]);

    pending.resolve({ outcome: 'applied', status: status('connected') });
    await flushPromises();
    expect(view.emitted('connected')).toEqual([[status('connected')]]);
    expect(view.emitted('busy')).toEqual([[true], [false]]);
  });

  it('drops a preview that arrives after the screen closed', async () => {
    const pending = Promise.withResolvers<Review>();
    const calls = mockInstaller({
      preview: () => pending.promise,
    });
    const view = mount(ConnectScreen, { attachTo: document.body });
    await flushPromises();
    view.unmount();
    pending.resolve(connectReview());
    await flushPromises();
    expect(calls.cancel).toEqual([{ id: 'connect-fixture' }]);
  });

  it('keeps its live region in the page and changes only its text', async () => {
    mockInstaller();
    const view = await render();
    const live = view.find('[data-test="live"]');
    expect(live.attributes('role')).toBe('status');
    expect(live.text()).toBe('');
  });

  it('warns on a development build that edits the real home', async () => {
    mockInstaller();
    const plain = await render();
    expect(plain.find('[data-test="dev-warning"]').exists()).toBe(false);
    plain.unmount();

    mockInstaller({ preview: () => ({ ...connectReview(), dev_warning: DEV_WARNING }) });
    const view = await render();
    const warning = view.find('[data-test="dev-warning"]');
    expect(warning.find('h2').text()).toBe('Development build: real settings');
    expect(warning.find('[data-test="dev-warning-settings"]').text()).toBe(
      'Connecting edits your real Claude Code settings, ~/.claude/settings.json.',
    );
    expect(warning.find('[data-test="dev-warning-helper"]').text()).toContain(
      'target/debug/nakama',
    );
    expect(warning.find('[data-test="dev-warning-records"]').text()).toContain(
      'the same folder the released app uses',
    );
    expect(warning.text()).toContain('NAKAMA_INSTALLER_HOME');
    expect(await axeViolations(rootElement(view))).toEqual([]);
  });

  it('names the Claude Code the hooks are planned for, or says its version is unknown', async () => {
    mockInstaller();
    const unknown = await render();
    expect(unknown.find('[data-test="planned-for"]').text()).toContain('version could not be read');
    unknown.unmount();

    const planned_for = { version: '2.1.331', source: 'Claude Desktop' };
    mockInstaller({ preview: () => ({ ...connectReview(), planned_for }) });
    const view = await render();
    expect(view.find('[data-test="planned-for"]').text()).toBe(
      'For Claude Code 2.1.331 (Claude Desktop), the oldest that reads these settings.',
    );
    expect(await axeViolations(rootElement(view))).toEqual([]);
  });

  it('names the probe switch and its extra hooks on a development build', async () => {
    mockInstaller();
    const plain = await render();
    expect(plain.find('[data-test="probe-hooks"]').exists()).toBe(false);
    plain.unmount();

    const probe_hooks = {
      variable: 'NAKAMA_PROBE_EXTRA_HOOKS',
      events: ['Elicitation', 'PreCompact', 'SubagentStop'],
    };
    mockInstaller({ preview: () => ({ ...connectReview(), probe_hooks }) });
    const view = await render();
    const note = view.find('[data-test="probe-hooks"]');
    expect(note.find('code').text()).toBe('NAKAMA_PROBE_EXTRA_HOOKS=1');
    expect(note.text()).toContain('Elicitation, PreCompact, SubagentStop');
    expect(note.text()).toContain('start Nakama without it, then Disconnect and Connect again');
    expect(await axeViolations(rootElement(view))).toEqual([]);
  });

  // CPU-bound: axe over both themes takes several seconds on a slow runner.
  it('passes axe in both themes, folded and unfolded', async () => {
    mockInstaller();
    const view = await render();
    await view.findAll('[data-test="file"]')[1]?.trigger('click');
    expect(await axeViolations(rootElement(view))).toEqual([]);
    await view.find('[data-test="diff-fold"] button').trigger('click');
    expect(await axeViolations(rootElement(view))).toEqual([]);
  }, 20_000);
});
