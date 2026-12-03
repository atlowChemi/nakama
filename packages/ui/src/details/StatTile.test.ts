import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';

import DetailList from './DetailList.vue';
import StatTile from './StatTile.vue';

describe('StatTile', () => {
  it('shows its figure, or a dash read as not available', () => {
    expect(mount(StatTile, { props: { label: 'Tokens', value: '2.4M' } }).text()).toBe(
      'Tokens2.4M',
    );
    expect(mount(StatTile, { props: { label: 'Tokens' } }).text()).toBe('Tokens—not available');
  });
});

describe('DetailList', () => {
  it('pairs each label with its value, in order', () => {
    const wrapper = mount(DetailList, {
      props: {
        items: [
          { id: 'a', label: 'State', value: 'Idle' },
          { id: 'b', label: 'Started', value: '09:12' },
        ],
      },
    });
    expect(wrapper.findAll('dt').map((dt) => dt.text())).toEqual(['State', 'Started']);
    expect(wrapper.findAll('dd').map((dd) => dd.text())).toEqual(['Idle', '09:12']);
  });
});
