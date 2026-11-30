import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { createMemoryHistory, type Router } from 'vue-router';

import App from '../App.vue';
import { createAppRouter } from '../shell/router';

export interface MountedApp {
  readonly wrapper: VueWrapper;
  readonly router: Router;
}

/**
 * Mounts the whole window (shell, sidebar and router) on `path`, in memory, attached to the
 * document so focus and axe work. Mock the backend (mockIPC) first.
 */
export async function mountApp(path = '/'): Promise<MountedApp> {
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  const wrapper = mount(App, { attachTo: document.body, global: { plugins: [router] } });
  await router.isReady();
  await flushPromises();
  return { wrapper, router };
}
