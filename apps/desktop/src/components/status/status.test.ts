import { describe, expect, it } from 'vitest';

import { type DisplayStatus, displayStatus, STATUS_APPEARANCE, type SessionStatus } from './status';

const STATUSES: SessionStatus[] = ['needs_you', 'working', 'idle', 'ended'];

describe('displayStatus', () => {
  it('shows the status itself when nothing is unread', () => {
    for (const status of STATUSES) {
      expect(displayStatus(status)).toBe(status);
      expect(displayStatus(status, false)).toBe(status);
    }
  });

  it('layers Unread on Idle only (Q29)', () => {
    expect(displayStatus('idle', true)).toBe('unread');
    expect(displayStatus('needs_you', true)).toBe('needs_you');
    expect(displayStatus('working', true)).toBe('working');
    expect(displayStatus('ended', true)).toBe('ended');
  });
});

describe('STATUS_APPEARANCE', () => {
  const entries = Object.entries(STATUS_APPEARANCE) as [
    DisplayStatus,
    (typeof STATUS_APPEARANCE)[DisplayStatus],
  ][];

  const distinct = (key: 'shape' | 'label' | 'tone'): number =>
    new Set(entries.map(([, appearance]) => appearance[key])).size;

  it('gives every status its own dot shape, label and tone', () => {
    expect([distinct('shape'), distinct('label'), distinct('tone')]).toEqual([5, 5, 5]);
  });

  it('uses the design boards’ labels and shapes for the designed statuses', () => {
    expect(STATUS_APPEARANCE.needs_you).toMatchObject({ label: 'Needs you', shape: 'solid' });
    expect(STATUS_APPEARANCE.working).toMatchObject({ label: 'Working', shape: 'spinning-ring' });
    expect(STATUS_APPEARANCE.idle).toMatchObject({ label: 'Idle', shape: 'ring' });
  });
});
