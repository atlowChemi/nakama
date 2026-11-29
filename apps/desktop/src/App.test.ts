import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import App from './App.vue';

describe('App', () => {
  afterEach(() => {
    clearMocks();
  });

  it('shows Home, with the Projects section, as its main view', async () => {
    mockIPC((cmd) => (cmd === 'list_sessions' ? [] : undefined), { shouldMockEvents: true });

    const wrapper = mount(App);
    await flushPromises();

    expect(wrapper.find('main h1').text()).toBe('Home');
    expect(wrapper.find('#projects-heading').text()).toBe('Projects');
    wrapper.unmount();
  });
});
