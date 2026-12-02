import { setTheme } from '@nakama/ui/styles/theme';
import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it } from 'vitest';

import { STORAGE_KEYS } from '../../shell/storage';
import { chooseAppearance, savedAppearance, systemText } from './appearance';
import AppearanceSetting from './AppearanceSetting.vue';

describe('appearance', () => {
  afterEach(() => {
    localStorage.clear();
    setTheme('system');
  });

  it('defaults to System, also over a value it does not know', () => {
    expect(savedAppearance()).toBe('system');
    localStorage.setItem(STORAGE_KEYS.appearance, 'sepia');
    expect(savedAppearance()).toBe('system');
  });

  it('applies a choice at once and saves it', () => {
    chooseAppearance('light');
    expect(document.documentElement.dataset['theme']).toBe('light');
    expect(savedAppearance()).toBe('light');

    chooseAppearance('system');
    expect(document.documentElement.dataset['theme']).toBeUndefined();
    expect(savedAppearance()).toBe('system');
  });

  it('says which appearance System follows', () => {
    expect(systemText('dark')).toBe('System follows your Mac, which is in Dark mode now.');
    expect(systemText('light')).toBe('System follows your Mac, which is in Light mode now.');
  });

  it(
    'offers Light, System and Dark as one radio group',
    async () => {
      const wrapper = mount(AppearanceSetting, { attachTo: document.body });
      const radios = wrapper.findAll('input[type="radio"]');
      expect(radios.map((radio) => radio.element.parentElement?.textContent.trim())).toEqual([
        'Light',
        'System',
        'Dark',
      ]);
      expect(new Set(radios.map((radio) => radio.attributes('name')))).toEqual(
        new Set(['appearance']),
      );
      expect(wrapper.find('[data-test="appearance-follows"]').text()).toMatch(/^System follows/);

      await wrapper.find('[data-test="appearance-light"]').setValue(true);
      expect(document.documentElement.dataset['theme']).toBe('light');
      expect(localStorage.getItem(STORAGE_KEYS.appearance)).toBe('light');
      expect(await axeViolations(rootElement(wrapper))).toEqual([]);
      wrapper.unmount();
    },
    AXE_TIMEOUT_MS,
  );
});
