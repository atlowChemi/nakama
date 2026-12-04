import { getCurrentWindow } from '@tauri-apps/api/window';
import { onScopeDispose, type ShallowRef, shallowRef } from 'vue';

import { events } from '../../bindings';

/** Whether the window is shown now, as the window itself says; null when it cannot say. */
async function shownNow(): Promise<boolean | null> {
  try {
    const visible: unknown = await getCurrentWindow().isVisible();
    return typeof visible === 'boolean' ? visible : null;
  } catch {
    return null;
  }
}

/**
 * Whether Nakama shows the main window: false once it hides it (closing the window hides it, PRD
 * 06 FR-1), true again once it shows it. The webview's own `visibilitychange` is not used: it also
 * fires when another window covers this one or another Space is in front, and a reader switching
 * apps would lose their place. It starts as the window says it is when the caller mounts, so a view
 * that mounts in a hidden window (a login launch) reads nothing until the window shows; until the
 * window answers, shown. Call it in a component's setup.
 */
export function useWindowShown(): Readonly<ShallowRef<boolean>> {
  const shown = shallowRef(true);
  let disposed = false;
  /** An event came: it is newer than the window's first answer. */
  let told = false;
  let unlisten: (() => void) | null = null;
  void events.mainWindowShown
    .listen(({ payload }) => {
      told = true;
      shown.value = payload.shown;
    })
    .then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
      return stop;
    });
  void shownNow().then((now) => {
    if (now !== null && !told && !disposed) shown.value = now;
    return now;
  });
  onScopeDispose(() => {
    disposed = true;
    unlisten?.();
    unlisten = null;
  });
  return shown;
}
