import { enableAutoUnmount, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';
import { h } from 'vue';

import { axeViolations } from '../../test-utils/axe';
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

  it('has no axe violations in either theme', async () => {
    const wrapper = mount(
      {
        render: () =>
          h(
            'div',
            CASES.map((props) => h(StatusPill, props)),
          ),
      },
      { attachTo: document.body },
    );

    expect(await axeViolations(wrapper.element)).toEqual([]);
  });
});

describe('StatusDot', () => {
  it('is an image named by its label when it stands alone', () => {
    const wrapper = mount(StatusDot, { props: { status: 'needs_you', label: 'Needs you' } });

    expect(wrapper.attributes('role')).toBe('img');
    expect(wrapper.attributes('aria-label')).toBe('Needs you');
    expect(wrapper.attributes('aria-hidden')).toBeUndefined();
  });

  it('has no axe violations in either theme, labelled or not', async () => {
    const wrapper = mount(
      {
        render: () =>
          h('p', [
            h(StatusDot, { status: 'working', label: 'Working' }),
            h(StatusDot, { status: 'idle' }),
            ' Idle',
          ]),
      },
      { attachTo: document.body },
    );

    expect(await axeViolations(wrapper.element)).toEqual([]);
  });
});
