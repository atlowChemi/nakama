import { onScopeDispose, type ShallowRef, shallowRef } from 'vue';

import { events } from '../../bindings';

/**
 * Whether Nakama shows the main window: false once it hides it (closing the window hides it, PRD
 * 06 FR-1), true again once it shows it. The webview's own `visibilitychange` is not used: it also
 * fires when another window covers this one or another Space is in front, and a reader switching
 * apps would lose their place. Shown until Nakama says otherwise: a page only runs a screen while
 * its window is open. Call it in a component's setup.
 */
export function useWindowShown(): Readonly<ShallowRef<boolean>> {
  const shown = shallowRef(true);
  let disposed = false;
  let unlisten: (() => void) | null = null;
  void events.mainWindowShown
    .listen(({ payload }) => {
      shown.value = payload.shown;
    })
    .then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
      return stop;
    });
  onScopeDispose(() => {
    disposed = true;
    unlisten?.();
    unlisten = null;
  });
  return shown;
}
