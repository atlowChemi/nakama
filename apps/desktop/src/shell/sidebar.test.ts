import { describe, expect, it } from 'vitest';

import type { ConnectionStatus, InstallerError } from '../bindings';
import { status } from '../screens/connect/fixtures';
import { summary } from '../screens/home/fixtures';
import {
  BADGE_MAX,
  badgeText,
  homeLabel,
  needsYouCount,
  sourceLines,
  sourceTooltip,
} from './sidebar';

describe('needsYouCount', () => {
  it('counts only Needs you: Idle, Working and Ended never count', () => {
    expect(
      needsYouCount([
        summary('a', { status: 'needs_you' }),
        summary('b', { status: 'idle' }),
        summary('c', { status: 'working' }),
        summary('d', { status: 'ended' }),
      ]),
    ).toBe(1);
    expect(needsYouCount([])).toBe(0);
  });
});

describe('homeLabel', () => {
  it('names the count with Home, in the singular and plural', () => {
    expect(homeLabel(0)).toBe('Home');
    expect(homeLabel(1)).toBe('Home, 1 session needs you');
    expect(homeLabel(3)).toBe('Home, 3 sessions need you');
  });
});

describe('badgeText', () => {
  it('caps the count at 99+', () => {
    expect(badgeText(1)).toBe('1');
    expect(badgeText(BADGE_MAX)).toBe('99');
    expect(badgeText(BADGE_MAX + 1)).toBe('99+');
    expect(badgeText(122)).toBe('99+');
  });
});

/** The first footer line for a status. */
function line(current: ConnectionStatus | null, error: InstallerError | null = null) {
  const [first] = sourceLines(current, error);
  if (!first) throw new Error('no line');
  return first;
}

/** How a status looks in the footer. */
function look(current: ConnectionStatus | null, error: InstallerError | null = null) {
  const { detail, tone, shape, action } = line(current, error);
  return { detail, tone, shape, action };
}

describe('sourceLines', () => {
  it('gives each state its own color and shape, never color alone', () => {
    expect(look(status('connected'))).toEqual({
      detail: 'Connected · hooks',
      tone: 'connected',
      shape: 'solid',
      action: null,
    });
    expect(look(status('needs_repair'))).toEqual({
      detail: 'Needs attention',
      tone: 'attention',
      shape: 'ring-dot',
      action: 'Review and reconnect',
    });
    expect(look(status('not_connected'))).toEqual({
      detail: 'Not connected',
      tone: 'off',
      shape: 'ring',
      action: 'Connect Claude Code',
    });
    expect(look(status('error'))).toEqual({
      detail: 'Couldn’t check',
      tone: 'off',
      shape: 'dash',
      action: null,
    });
  });

  it('puts hooks blocked by a setting above every state', () => {
    for (const state of ['connected', 'not_connected', 'needs_repair'] as const) {
      const blocked: ConnectionStatus = {
        ...status(state),
        blocked: [
          {
            reason: 'managed_hooks_only',
            source: '/Library/Application Support/ClaudeCode/managed-settings.json',
            message: 'A policy allows only managed hooks.',
          },
        ],
      };
      expect(look(blocked)).toEqual({
        detail: 'Hooks blocked',
        tone: 'attention',
        shape: 'ring-dot',
        action: 'Review',
      });
    }
  });

  it('flags a connected Claude Code that is not reporting, with no link (Q40)', () => {
    const quiet: ConnectionStatus = {
      ...status('connected'),
      reporting: { state: 'not_reporting', message: 'Run /doctor.' },
    };
    expect(look(quiet)).toEqual({
      detail: 'May not be reporting',
      tone: 'attention',
      shape: 'ring-dot',
      action: null,
    });
    expect(sourceTooltip(line(quiet))).toBe('Claude Code may not be reporting');
    // Blocked hooks explain the silence themselves.
    expect(
      look({
        ...quiet,
        blocked: [
          { reason: 'disabled_by_user', source: '~/.claude/settings.json', message: 'Off.' },
        ],
      }).detail,
    ).toBe('Hooks blocked');
    expect(
      look({ ...status('connected'), reporting: { state: 'reporting', message: null } }).detail,
    ).toBe('Connected · hooks');
  });

  it('is checking until the backend answers, and says so when it cannot', () => {
    expect(look(null).detail).toBe('Checking…');
    expect(look(null, { kind: 'other', message: 'no backend', path: null }).detail).toBe(
      'Couldn’t check',
    );
  });

  it('sums up the state for the rail tooltip, with what its link does', () => {
    expect(sourceTooltip(line(status('connected')))).toBe('Claude Code connected');
    expect(sourceTooltip(line(status('not_connected')))).toBe(
      'Claude Code not connected. Connect Claude Code',
    );
  });
});
