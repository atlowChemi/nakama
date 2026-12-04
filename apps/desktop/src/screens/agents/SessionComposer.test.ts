import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type {
  Item,
  MessagingError,
  QueuedPrompt,
  SentMessage,
  SessionSummary,
} from '../../bindings';
import { NOT_DELIVERED_AFTER_MS } from '../../replies/delivery';
import { summary } from '../home/fixtures';
import { MAX_MESSAGE_CHARS } from './composer';
import SessionComposer from './SessionComposer.vue';
import { RECHECK_MS } from './useComposer';

const LIVE = summary('s1', { process: { pid: 4242, liveness: 'running' } });

/** Each command, with its arguments. */
let calls: { cmd: string; args: unknown }[] = [];
let statusError: MessagingError | null = null;
let sendError: unknown = null;
/** What the backend's outbox holds: `sent_messages` returns it, `send_message` adds to it. */
let outbox: SentMessage[] = [];
let wrapper: VueWrapper | null = null;

beforeEach(() => {
  calls = [];
  statusError = null;
  sendError = null;
  outbox = [];
  mockIPC((cmd, args) => {
    calls.push({ cmd, args });
    if (cmd === 'messaging_status' && statusError) {
      // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
      throw statusError;
    }
    if (cmd === 'send_message') {
      if (sendError) {
        // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
        throw sendError;
      }
      const text =
        typeof args === 'object' && args !== null && 'text' in args && typeof args.text === 'string'
          ? args.text
          : '';
      const message = { text, at_ms: Date.now() };
      outbox.push(message);
      return message;
    }
    // The outbox is session s1's.
    if (cmd === 'sent_messages') return JSON.stringify(args).includes('"s1"') ? outbox : [];
    return null;
  });
});

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  clearMocks();
  vi.useRealTimers();
});

async function render(
  session: SessionSummary = LIVE,
  items: readonly Item[] = [],
  queued: readonly QueuedPrompt[] = [],
  reading: { loaded: boolean; unreadable: boolean } = { loaded: true, unreadable: false },
): Promise<VueWrapper> {
  wrapper = mount(SessionComposer, { props: { session, items, queued, ...reading } });
  await flushPromises();
  return wrapper;
}

async function write(view: VueWrapper, text: string): Promise<void> {
  await view.get('[data-test="composer-field"]').setValue(text);
  await view.get('[data-test="composer"]').trigger('submit');
  await flushPromises();
}

function delivered(text: string): Item {
  return {
    id: 'p1',
    at_ms: Date.now(),
    kind: 'prompt',
    text,
    author: { type: 'inbox', sent_from_nakama: true, sent_at_ms: Date.now() },
  };
}

function deliveryOf(view: VueWrapper): string[] {
  return view.findAll('[data-test="composer-delivery"]').map((line) => line.text());
}

describe('SessionComposer (RPL-4)', () => {
  it('sends the draft as a message and follows it to Delivered (AC-3)', async () => {
    const view = await render();
    expect(calls.map((call) => call.cmd).toSorted()).toEqual(['messaging_status', 'sent_messages']);
    expect(view.get('[data-test="composer-helper"]').text()).toBe(
      'Arrives as a message from another session. It can’t approve permissions; use the cards for those.',
    );

    await write(view, 'Run the tests');
    expect(calls.at(-1)).toEqual({
      cmd: 'send_message',
      args: { key: { source: 'claude-code', id: 's1' }, text: 'Run the tests' },
    });
    expect(view.get<HTMLTextAreaElement>('[data-test="composer-field"]').element.value).toBe('');
    expect(deliveryOf(view)).toEqual(['Sent']);
    expect(view.get('[data-test="composer-pending"] article').text()).toContain('Sent from Nakama');

    await view.setProps({ queued: [{ text: 'Run the tests', at_ms: Date.now() }] });
    expect(deliveryOf(view)).toEqual(['Waiting: the session takes it when it’s free']);

    await view.setProps({ items: [delivered('Run the tests')], queued: [] });
    expect(view.find('[data-test="composer-pending"]').exists()).toBe(false);
    expect(view.get('[data-test="composer-status"]').text()).toBe('Delivered');
  });

  it('shows Not delivered when the transcript shows nothing in time', async () => {
    vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
    const view = await render();
    await write(view, 'Hello');
    expect(deliveryOf(view)).toEqual(['Sent']);
    vi.advanceTimersByTime(NOT_DELIVERED_AFTER_MS + 15_000);
    await flushPromises();
    expect(deliveryOf(view)).toEqual([
      'Not delivered: the session did not show it within 5 minutes',
    ]);
  });

  it('shows Messaging unavailable when the inbox socket is gone, and sends nothing (AC-5)', async () => {
    statusError = { kind: 'socket_missing' };
    const view = await render();
    const block = view.get('[data-test="composer-unavailable"]');
    expect(block.text()).toContain('Messaging unavailable');
    expect(block.text()).toContain('The session’s inbox is gone.');
    expect(view.find('[data-test="composer-field"]').exists()).toBe(false);
    expect(calls.some((call) => call.cmd === 'send_message')).toBe(false);
  });

  it('does not ask a session that is not running', async () => {
    const view = await render(summary('s1', { process: null }));
    expect(calls.map((call) => call.cmd)).toEqual(['sent_messages']);
    expect(view.get('[data-test="composer-unavailable"]').text()).toContain(
      'The session is not running.',
    );
    await view.setProps({ session: summary('s1', { process: { pid: 1, liveness: 'unknown' } }) });
    expect(view.get('[data-test="composer-unavailable"]').text()).toContain(
      'Nakama can’t confirm the session is running.',
    );
  });

  it('turns unavailable when a send finds the socket gone, and keeps the text', async () => {
    const view = await render();
    sendError = { kind: 'socket_missing' };
    await view.get('[data-test="composer-field"]').setValue('Keep me');
    await view.get('[data-test="composer"]').trigger('submit');
    await flushPromises();
    expect(view.get('[data-test="composer-unavailable"]').text()).toContain('inbox is gone');
    statusError = null;
    sendError = null;
    // The session's next event checks again; the text is still there.
    await view.setProps({ session: { ...LIVE, last_event_at: LIVE.last_event_at + 1 } });
    await flushPromises();
    expect(view.get<HTMLTextAreaElement>('[data-test="composer-field"]').element.value).toBe(
      'Keep me',
    );
  });

  it.each<MessagingError>([
    { kind: 'timed_out' },
    { kind: 'write_failed', message: 'broken pipe' },
  ])('follows a message that failed with %o as sent: it may have arrived', async (error) => {
    const view = await render();
    sendError = error;
    await write(view, 'Hello');
    expect(deliveryOf(view)).toEqual(['Sent']);
    const note = view.get('[data-test="composer-note"]');
    expect(note.text()).toBe(
      'The session may not have taken your message. It shows as delivered if it arrives.',
    );
    expect(note.attributes('role')).toBe('status');
  });

  it('keeps the text after a send that failed before writing, and does not follow it (review C)', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const view = await render();
    sendError = { kind: 'failed', message: 'permission denied' };
    await write(view, 'Hello');
    expect(deliveryOf(view)).toEqual([]);
    expect(view.get('[data-test="composer-unavailable"]').text()).toContain(
      'Nakama could not post the message.',
    );
    // A one-off failure: the inbox is checked again soon, not only on the session's next event.
    const checks = calls.filter((call) => call.cmd === 'messaging_status').length;
    vi.advanceTimersByTime(RECHECK_MS);
    await flushPromises();
    expect(calls.filter((call) => call.cmd === 'messaging_status')).toHaveLength(checks + 1);
    expect(view.find('[data-test="composer-unavailable"]').exists()).toBe(false);
    expect(view.get<HTMLTextAreaElement>('[data-test="composer-field"]').element.value).toBe(
      'Hello',
    );
  });

  it('keeps the text and the composer when the call itself fails (review C)', async () => {
    const view = await render();
    sendError = new Error('IPC failed');
    await write(view, 'Hello');
    expect(deliveryOf(view)).toEqual([]);
    expect(view.get<HTMLTextAreaElement>('[data-test="composer-field"]').element.value).toBe(
      'Hello',
    );
    expect(view.find('[data-test="composer-unavailable"]').exists()).toBe(false);
    expect(view.get('[data-test="composer-note"]').text()).toBe(
      'Nakama could not post the message. Try again.',
    );
  });

  it('follows the messages sent before it opened, so Not delivered is seen on coming back', async () => {
    const now = Date.now();
    outbox = [
      { text: 'An hour and more ago', at_ms: now - 2 * 60 * 60 * 1000 },
      { text: 'Lost', at_ms: now - NOT_DELIVERED_AFTER_MS - 1000 },
      { text: 'Arrived', at_ms: now - 60_000 },
    ];
    const arrived = { ...delivered('Arrived'), at_ms: now - 59_000 };
    const view = await render(LIVE, [arrived]);
    expect(deliveryOf(view)).toEqual([
      'Not delivered: the session did not show it within 5 minutes',
    ]);
    expect(view.get('[data-test="composer-pending"]').text()).toContain('Lost');
  });

  it('shows nothing pending until the conversation is read', async () => {
    outbox = [{ text: 'Arrived', at_ms: Date.now() }];
    const view = await render(LIVE, [], [], { loaded: false, unreadable: false });
    expect(view.find('[data-test="composer-pending"]').exists()).toBe(false);
    await view.setProps({ items: [delivered('Arrived')], loaded: true });
    expect(view.find('[data-test="composer-pending"]').exists()).toBe(false);
    expect(view.get('[data-test="composer-status"]').text()).toBe('Delivered');
  });

  it('says delivery cannot be checked while the transcript cannot be read', async () => {
    const view = await render(LIVE, [], [], { loaded: true, unreadable: true });
    await write(view, 'Hello');
    expect(deliveryOf(view)).toEqual(['Delivery can’t be checked: the transcript can’t be read']);
  });

  it('sends nothing longer than the limit, and says so', async () => {
    const view = await render();
    await write(view, 'x'.repeat(MAX_MESSAGE_CHARS + 1));
    expect(calls.some((call) => call.cmd === 'send_message')).toBe(false);
    expect(view.get('[data-test="composer-note"]').text()).toBe(
      'Messages are limited to 20,000 characters.',
    );
  });

  it('starts empty for another session', async () => {
    const view = await render();
    await write(view, 'Hello');
    await view.setProps({ session: summary('s2', { process: LIVE.process }) });
    await flushPromises();
    expect(view.find('[data-test="composer-pending"]').exists()).toBe(false);
  });

  it('sends nothing blank', async () => {
    const view = await render();
    await write(view, '   ');
    expect(calls.some((call) => call.cmd === 'send_message')).toBe(false);
  });
});
