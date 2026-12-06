import type { EventCallback, UnlistenFn } from '@tauri-apps/api/event';
import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type EffectScope, effectScope } from 'vue';

import type { SessionsChanged, SessionsRemoved, SessionSummary } from '../bindings';
import { type Sessions, sessionId, useSessions } from './useSessions';

const bindings = vi.hoisted(() => ({
  listSessions: vi.fn<() => Promise<SessionSummary[]>>(),
  listen: vi.fn<(handler: EventCallback<SessionsChanged>) => Promise<UnlistenFn>>(),
  listenRemoved: vi.fn<(handler: EventCallback<SessionsRemoved>) => Promise<UnlistenFn>>(),
}));

vi.mock('../bindings', () => ({
  commands: { listSessions: bindings.listSessions },
  events: {
    sessionsChanged: { listen: bindings.listen },
    sessionsRemoved: { listen: bindings.listenRemoved },
  },
}));

function summary(
  id: string,
  lastEventAt: number,
  overrides: Partial<SessionSummary> = {},
): SessionSummary {
  return {
    key: { source: 'claude-code', id },
    status: 'idle',
    status_since: lastEventAt,
    title: null,
    cwd: '/work/nakama',
    project_dir: '/work/nakama',
    start_cwd: '/work/nakama',
    project: null,
    tool: { kind: 'claude_code' },
    launcher: null,
    parent: null,
    running_tool: null,
    attention: null,
    attentions: [],
    plan: null,
    plan_at: null,
    permission_mode: null,
    effort: null,
    process: null,
    transcript_path: null,
    subagents: [],
    error: null,
    last_prompt_preview: null,
    last_message_preview: null,
    last_message_at: null,
    unread: false,
    end_reason: null,
    first_event_at: 1,
    last_event_at: lastEventAt,
    last_event_kind: 'turn.finished',
    ...overrides,
  };
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

let handler: EventCallback<SessionsChanged> | null = null;
let removedHandler: EventCallback<SessionsRemoved> | null = null;
const unlisten = vi.fn<UnlistenFn>();
let scope: EffectScope;

/** Delivers a `sessions_changed` event, as Tauri would. */
function emit(...sessions: SessionSummary[]): void {
  if (!handler) throw new Error('nothing is listening');
  handler({ event: 'sessions-changed', id: 1, payload: { sessions } });
}

/** Delivers a `sessions_changed` event that also hides the sessions with these ids. */
function emitHiding(hidden: string[], ...sessions: SessionSummary[]): void {
  if (!handler) throw new Error('nothing is listening');
  handler({
    event: 'sessions-changed',
    id: 1,
    payload: { sessions, hidden: hidden.map((id) => ({ source: 'claude-code', id })) },
  });
}

/** Delivers a `sessions_removed` event, as Tauri would. */
function emitRemoved(...ids: string[]): void {
  if (!removedHandler) throw new Error('nothing is listening');
  removedHandler({
    event: 'sessions-removed',
    id: 2,
    payload: { sessions: ids.map((id) => ({ source: 'claude-code', id })) },
  });
}

function start(): Sessions {
  scope = effectScope();
  const sessions = scope.run(useSessions);
  if (!sessions) throw new Error('the scope did not run');
  return sessions;
}

const ids = (sessions: Sessions): string[] => sessions.sessions.value.map((s) => s.key.id);

describe('useSessions', () => {
  beforeEach(() => {
    handler = null;
    removedHandler = null;
    bindings.listen.mockImplementation((callback) => {
      handler = callback;
      return Promise.resolve(unlisten);
    });
    bindings.listenRemoved.mockImplementation((callback) => {
      removedHandler = callback;
      return Promise.resolve(unlisten);
    });
  });

  afterEach(() => {
    scope.stop();
    vi.resetAllMocks();
  });

  it('lists the sessions, newest first, after it starts listening', async () => {
    bindings.listSessions.mockResolvedValue([summary('b', 10), summary('a', 30)]);

    const sessions = start();
    expect(sessions.loading.value).toBe(true);
    await flushPromises();

    expect(ids(sessions)).toEqual(['a', 'b']);
    expect(sessions.loading.value).toBe(false);
    expect(sessions.error.value).toBeNull();
    expect(sessions.byId.value.get('claude-code:a')?.last_event_at).toBe(30);
    // Listening first, so no change is lost between the two.
    expect(bindings.listen.mock.invocationCallOrder[0]).toBeLessThan(
      bindings.listSessions.mock.invocationCallOrder[0] ?? 0,
    );
  });

  it('applies sessions_changed without listing again', async () => {
    bindings.listSessions.mockResolvedValue([summary('a', 30), summary('b', 10)]);
    const sessions = start();
    await flushPromises();

    emit(
      summary('b', 40, {
        status: 'working',
        running_tool: { tool_name: 'Bash', summary: 'make', since: 40 },
      }),
      summary('c', 35, { status: 'needs_you', last_event_kind: 'attention.requested' }),
    );
    emit(
      summary('a', 32, { status: 'ended', end_reason: 'logout', last_event_kind: 'session.ended' }),
    );

    expect(ids(sessions)).toEqual(['b', 'c', 'a']);
    expect(sessions.byId.value.get('claude-code:c')?.last_event_kind).toBe('attention.requested');
    expect(sessions.byId.value.get('claude-code:a')).toMatchObject({
      status: 'ended',
      end_reason: 'logout',
      last_event_kind: 'session.ended',
    });
    expect(sessions.byId.value.get('claude-code:b')?.status).toBe('working');
    expect(sessions.byId.value.get('claude-code:c')?.status).toBe('needs_you');
    expect(bindings.listSessions).toHaveBeenCalledTimes(1);
  });

  it('holds back events while the list is in flight, and never lets them undo it', async () => {
    const list = deferred<SessionSummary[]>();
    bindings.listSessions.mockReturnValue(list.promise);
    const sessions = start();
    await flushPromises();

    // A change committed after the list's snapshot, and one from before it.
    emit(summary('b', 40, { status: 'working' }));
    emit(summary('a', 5, { status: 'working' }));
    expect(ids(sessions)).toEqual([]);

    list.resolve([summary('a', 30), summary('b', 10)]);
    await flushPromises();

    expect(sessions.byId.value.get('claude-code:b')?.status).toBe('working');
    expect(sessions.byId.value.get('claude-code:a')).toEqual(summary('a', 30));
    expect(ids(sessions)).toEqual(['b', 'a']);
  });

  it('drops the sessions retention deleted', async () => {
    bindings.listSessions.mockResolvedValue([summary('a', 30), summary('b', 10)]);
    const sessions = start();
    await flushPromises();

    emitRemoved('b', 'gone');

    expect(ids(sessions)).toEqual(['a']);
    // A later event for the same key is a new session.
    emit(summary('b', 50));
    expect(ids(sessions)).toEqual(['b', 'a']);
  });

  it('holds back a removal while the list is in flight, in order with the changes', async () => {
    const list = deferred<SessionSummary[]>();
    bindings.listSessions.mockReturnValue(list.promise);
    const sessions = start();
    await flushPromises();

    emitRemoved('a');
    emit(summary('c', 60));
    list.resolve([summary('a', 30), summary('b', 10)]);
    await flushPromises();

    expect(ids(sessions)).toEqual(['c', 'b']);
  });

  it('drops the sessions the ignore list hides, and shows them again when sent', async () => {
    bindings.listSessions.mockResolvedValue([summary('a', 30), summary('b', 10)]);
    const sessions = start();
    await flushPromises();

    emitHiding(['a', 'unknown'], summary('b', 40));
    expect(ids(sessions)).toEqual(['b']);
    expect(sessions.byId.value.get('claude-code:b')?.last_event_at).toBe(40);

    // The list changed back: the session is sent again, as a summary.
    emit(summary('a', 30));
    expect(ids(sessions)).toEqual(['b', 'a']);
  });

  it('applies hidden sessions held back while the list is in flight', async () => {
    const list = deferred<SessionSummary[]>();
    bindings.listSessions.mockReturnValue(list.promise);
    const sessions = start();
    await flushPromises();

    emitHiding(['a']);
    list.resolve([summary('a', 30), summary('b', 10)]);
    await flushPromises();

    expect(ids(sessions)).toEqual(['b']);
  });

  it('stops listening when its scope ends', async () => {
    bindings.listSessions.mockResolvedValue([]);
    start();
    await flushPromises();

    scope.stop();

    // Both events.
    expect(unlisten).toHaveBeenCalledTimes(2);
  });

  it('stops listening when its scope ends before the listener is set up', async () => {
    const listening = deferred<UnlistenFn>();
    bindings.listen.mockReturnValue(listening.promise);
    start();

    scope.stop();
    listening.resolve(unlisten);
    await flushPromises();

    expect(unlisten).toHaveBeenCalledTimes(2);
    expect(bindings.listSessions).not.toHaveBeenCalled();
  });

  it('reports a failed list, and clears the error on a reload that succeeds', async () => {
    bindings.listSessions.mockRejectedValueOnce({ kind: 'unavailable' });
    const sessions = start();
    await flushPromises();

    expect(sessions.error.value).toEqual({ kind: 'unavailable' });
    expect(sessions.loading.value).toBe(false);

    bindings.listSessions.mockResolvedValueOnce([summary('a', 30)]);
    await sessions.reload();

    expect(sessions.error.value).toBeNull();
    expect(ids(sessions)).toEqual(['a']);
  });

  it('reports a failure from Tauri itself as a storage error', async () => {
    bindings.listen.mockRejectedValue(new Error('no backend'));
    const sessions = start();
    await flushPromises();

    expect(sessions.error.value).toEqual({ kind: 'storage', message: 'no backend' });
    expect(sessions.loading.value).toBe(false);
    expect(bindings.listSessions).not.toHaveBeenCalled();
    // The listener that was set up is not left behind.
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('keys sessions by source and id', () => {
    expect(sessionId({ source: 'opencode', id: 'x1' })).toBe('opencode:x1');
  });
});
