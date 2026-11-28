import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import App from './App.vue';

describe('App', () => {
  afterEach(() => {
    clearMocks();
  });

  it('renders the name and version from the app_info command', async () => {
    mockIPC((cmd) => (cmd === 'app_info' ? { name: 'Nakama', version: '1.2.3' } : undefined));

    const wrapper = mount(App);
    await flushPromises();

    expect(wrapper.find('h1').text()).toBe('Nakama');
    expect(wrapper.find('[data-test="app-info"]').text()).toBe('Nakama 1.2.3');
  });

  it('shows the error when the command fails', async () => {
    mockIPC(() => {
      throw new Error('no backend');
    });

    const wrapper = mount(App);
    await flushPromises();

    expect(wrapper.find('[role="alert"]').text()).toContain('no backend');
  });
});
