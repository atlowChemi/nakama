import { onMounted, ref } from 'vue';

import { type AppInfo, commands } from './bindings';

/** Loads the app's name and version through the typed `app_info` command. */
export function useAppInfo() {
  const info = ref<AppInfo | null>(null);
  const error = ref<string | null>(null);

  onMounted(async () => {
    try {
      info.value = await commands.appInfo();
    } catch (cause) {
      error.value = String(cause);
    }
  });

  return { info, error };
}
