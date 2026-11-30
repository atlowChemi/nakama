import { describe, expect, it } from 'vitest';

import { status } from '../screens/connect/fixtures';
import { summary } from '../screens/home/fixtures';
import { BADGE_MAX, badgeText, homeLabel, needsYouCount, sourceLines } from './sidebar';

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

describe('sourceLines', () => {
  it('lists Claude Code once connected', () => {
    expect(sourceLines(status('connected'), null)).toEqual([
      { kind: 'connected', name: 'Claude Code', via: 'hooks', note: null },
    ]);
  });

  it('asks for attention when the launch check could not repair the connection', () => {
    expect(sourceLines(status('needs_repair'), null)).toEqual([
      { kind: 'attention', name: 'Claude Code', note: 'Needs attention' },
    ]);
  });

  it('says nothing is connected, or that it could not check', () => {
    expect(sourceLines(status('not_connected'), null)).toEqual([{ kind: 'none' }]);
    expect(sourceLines(status('error'), null)).toEqual([
      { kind: 'error', text: 'Couldn’t check Claude Code' },
    ]);
  });

  it('is checking until the backend answers, and says so when it cannot', () => {
    expect(sourceLines(null, null)).toEqual([{ kind: 'checking' }]);
    expect(sourceLines(null, { kind: 'other', message: 'no backend', path: null })).toEqual([
      { kind: 'error', text: 'Couldn’t check Claude Code' },
    ]);
  });
});
