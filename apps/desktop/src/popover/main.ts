import { setTheme } from '@nakama/ui/styles/theme';
import { createApp } from 'vue';

import '@nakama/ui/styles/index.css';
import { savedAppearance } from '../screens/settings/appearance';
import { STORAGE_KEYS } from '../shell/storage';
import PopoverApp from './PopoverApp.vue';

// The window's appearance choice (Settings › Appearance), before the first paint, and again
// whenever the window changes it: both pages share their storage.
setTheme(savedAppearance());
window.addEventListener('storage', (event) => {
  if (event.key === STORAGE_KEYS.appearance || event.key === null) setTheme(savedAppearance());
});

createApp(PopoverApp).mount('#app');
