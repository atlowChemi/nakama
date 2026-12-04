import { describe, expect, it } from 'vitest';

import type { MessagingError } from '../../bindings';
import { summary } from '../home/fixtures';
import {
  COMPOSER_TEXT,
  isLive,
  isMessagingError,
  makesUnavailable,
  mayHaveArrived,
  notLiveReason,
  offersComposer,
  unavailableReason,
  waitsOnQuestion,
} from './composer';

const RUNNING = { pid: 4242, liveness: 'running' } as const;

describe('composer (RPL-4)', () => {
  it('says what a message can and cannot do (FR-11)', () => {
    expect(COMPOSER_TEXT.label).toBe('Message this session');
    expect(COMPOSER_TEXT.helper).toContain('It can’t approve permissions');
  });

  it('offers messaging only to a running Claude Code session', () => {
    expect(isLive(summary('s1', { process: RUNNING }))).toBe(true);
    expect(isLive(summary('s1', { process: null }))).toBe(false);
    expect(isLive(summary('s1', { process: { pid: 4242, liveness: 'exited' } }))).toBe(false);
    expect(isLive(summary('s1', { process: { pid: 4242, liveness: 'unknown' } }))).toBe(false);
    const opencode = summary('s1', { process: RUNNING });
    expect(isLive({ ...opencode, key: { source: 'opencode', id: 's1' } })).toBe(false);
  });

  it('shows no composer for a session that ended, or one that is not Claude Code’s', () => {
    expect(offersComposer(summary('s1', { status: 'ended' }))).toBe(false);
    expect(offersComposer(summary('s1', { status: 'idle' }))).toBe(true);
    const opencode = summary('s1');
    expect(offersComposer({ ...opencode, key: { source: 'opencode', id: 's1' } })).toBe(false);
  });

  it('says whether the session is known not to run, or not known to run', () => {
    expect(notLiveReason(summary('s1', { process: null }))).toBe('The session is not running.');
    expect(notLiveReason(summary('s1', { process: { pid: 1, liveness: 'exited' } }))).toBe(
      'The session is not running.',
    );
    expect(notLiveReason(summary('s1', { process: { pid: 1, liveness: 'unknown' } }))).toBe(
      'Nakama can’t confirm the session is running.',
    );
  });

  it('gives every reason messaging is unavailable in words (FR-13)', () => {
    const errors: MessagingError[] = [
      { kind: 'unavailable' },
      { kind: 'no_session' },
      { kind: 'not_claude_code' },
      { kind: 'not_live' },
      { kind: 'no_socket' },
      { kind: 'empty' },
      { kind: 'wrong_session' },
      { kind: 'socket_missing' },
      { kind: 'not_a_socket' },
      { kind: 'not_accepting' },
      { kind: 'timed_out' },
      { kind: 'too_long' },
    ];
    const reasons = new Set(errors.map((error) => unavailableReason(error)));
    expect(reasons.size).toBe(errors.length);
    expect(unavailableReason({ kind: 'socket_missing' })).toBe('The session’s inbox is gone.');
    expect(unavailableReason({ kind: 'failed', message: 'broken pipe' })).toBe(
      'Nakama could not post the message.',
    );
  });

  it('keeps the composer for a message that failed on its own', () => {
    expect(makesUnavailable({ kind: 'socket_missing' })).toBe(true);
    expect(makesUnavailable({ kind: 'not_live' })).toBe(true);
    // Failed before writing (a connection refused for permission, say): the inbox is unusable.
    expect(makesUnavailable({ kind: 'failed', message: 'x' })).toBe(true);
    expect(makesUnavailable({ kind: 'write_failed', message: 'x' })).toBe(false);
    expect(makesUnavailable({ kind: 'timed_out' })).toBe(false);
    expect(makesUnavailable({ kind: 'empty' })).toBe(false);
    expect(makesUnavailable({ kind: 'too_long' })).toBe(false);
  });

  it('follows as sent only what may have arrived (review C)', () => {
    expect(mayHaveArrived({ kind: 'write_failed', message: 'x' })).toBe(true);
    expect(mayHaveArrived({ kind: 'timed_out' })).toBe(true);
    expect(mayHaveArrived({ kind: 'failed', message: 'x' })).toBe(false);
    expect(mayHaveArrived({ kind: 'socket_missing' })).toBe(false);
    expect(mayHaveArrived({ kind: 'too_long' })).toBe(false);
  });

  it('knows a messaging error from anything else', () => {
    expect(isMessagingError({ kind: 'no_socket' })).toBe(true);
    expect(isMessagingError({ kind: 'write_failed', message: 'x' })).toBe(true);
    expect(isMessagingError({ kind: 'too_long' })).toBe(true);
    expect(isMessagingError({ kind: 'not_pending' })).toBe(false);
    expect(isMessagingError('no_socket')).toBe(false);
    expect(isMessagingError(null)).toBe(false);
  });

  it('says when a message will wait behind Claude Code’s own question (RPL-P3)', () => {
    const asking = summary('s1', {
      status: 'needs_you',
      attentions: [
        {
          request: {
            type: 'question',
            origin: 'ask_user_question',
            question: 'Which runtime?',
            options: [{ label: 'Node' }],
            multi_select: false,
          },
          since: 1,
          agent_id: null,
          mcp_server: null,
        },
      ],
    });
    expect(waitsOnQuestion(asking)).toBe(true);
    expect(waitsOnQuestion(summary('s1'))).toBe(false);
  });
});
