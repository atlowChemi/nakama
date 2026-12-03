import { enableAutoUnmount, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import { type SessionStatus } from './status';
import StatusDot from './StatusDot.vue';
import StatusPill from './StatusPill.vue';

enableAutoUnmount(afterEach);

const CASES: { status: SessionStatus; unread?: boolean; label: string; shape: string }[] = [
  { status: 'needs_you', label: 'Needs you', shape: 'solid' },
  { status: 'working', label: 'Working', shape: 'spinning-ring' },
  { status: 'idle', label: 'Idle', shape: 'ring' },
  { status: 'idle', unread: true, label: 'Unread', shape: 'ring-dot' },
  { status: 'ended', label: 'Ended', shape: 'dash' },
];

describe('StatusPill', () => {
  it.each(CASES)('shows $label with the $shape dot', ({ status, unread, label, shape }) => {
    const wrapper = mount(StatusPill, { props: { status, unread } });

    expect(wrapper.text()).toBe(label);
    const dot = wrapper.find('.dot');
    expect(dot.attributes('data-shape')).toBe(shape);
    expect(dot.classes()).toContain(`dot--${shape}`);
    // The label carries the meaning; the dot beside it is decoration.
    expect(dot.attributes('aria-hidden')).toBe('true');
  });

  it('shows what its slot holds after the label', () => {
    const wrapper = mount(StatusPill, {
      props: { status: 'idle', unread: true },
      slots: { default: () => ' · 8m' },
    });

    expect(wrapper.text()).toBe('Unread · 8m');
  });

  it('ignores unread on statuses other than Idle', () => {
    const wrapper = mount(StatusPill, { props: { status: 'working', unread: true } });

    expect(wrapper.text()).toBe('Working');
  });

  it('follows status changes', async () => {
    const wrapper = mount(StatusPill, { props: { status: 'working' } });
    await wrapper.setProps({ status: 'needs_you' });

    expect(wrapper.text()).toBe('Needs you');
    expect(wrapper.find('.dot').attributes('data-shape')).toBe('solid');
  });
});

describe('StatusDot', () => {
  it.each(CASES)(
    'is an image named $label by default, so a dot-only row still says its status',
    ({ status, unread, label }) => {
      const wrapper = mount(StatusDot, { props: { status, unread } });

      expect(wrapper.attributes('role')).toBe('img');
      expect(wrapper.attributes('aria-label')).toBe(label);
      expect(wrapper.attributes('aria-hidden')).toBeUndefined();
    },
  );

  it('takes a label of its own', () => {
    const wrapper = mount(StatusDot, { props: { status: 'working', label: 'Working on tests' } });

    expect(wrapper.attributes('role')).toBe('img');
    expect(wrapper.attributes('aria-label')).toBe('Working on tests');
  });

  it('is hidden from assistive technology when decorative', () => {
    const wrapper = mount(StatusDot, {
      props: { status: 'needs_you', label: 'Needs you', decorative: true },
    });

    expect(wrapper.attributes('aria-hidden')).toBe('true');
    expect(wrapper.attributes('role')).toBeUndefined();
    expect(wrapper.attributes('aria-label')).toBeUndefined();
  });
});
