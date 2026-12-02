import { createApp } from 'vue';

import '@nakama/ui/styles/index.css';
import App from './App.vue';
import { createAppRouter } from './shell/router';
import { startShell } from './shell/startup';

// Before the router reads the URL and before the first paint.
startShell();

createApp(App).use(createAppRouter()).mount('#app');
