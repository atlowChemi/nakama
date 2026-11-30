import { getCurrentScope, nextTick, onMounted, onScopeDispose } from 'vue';
import type { Router } from 'vue-router';

/** The shell's main area (AppShell.vue). */
export function mainArea(): HTMLElement | null {
  return document.querySelector<HTMLElement>('main[data-main]');
}

/**
 * Gives keyboard focus to the main area, so PageDown, Space and the arrow keys scroll it: it is
 * the window's only scroller (the page itself never scrolls). Leaves focus alone when it is
 * already inside the main area (a screen that focuses its own heading) or when the main area is
 * inert (a dialog is open over it). Never scrolls anything to bring it into view.
 */
export function focusMain(): void {
  const main = mainArea();
  if (!main || main.closest('[inert]')) return;
  if (document.activeElement instanceof Node && main.contains(document.activeElement)) return;
  main.focus({ preventScroll: true });
}

/**
 * Focus for the routed screen: on the main area at launch and after every route change (a
 * sidebar link, a deep link), so the keyboard scrolls the screen without a click first.
 */
export function useMainFocus(router: Router): void {
  const stop = router.afterEach((_to, _from, failure) => {
    if (failure) return;
    // After the new screen has rendered and run its own onMounted focus.
    void nextTick(focusMain);
  });
  onMounted(() => {
    if (document.activeElement === document.body || document.activeElement === null) focusMain();
  });
  if (getCurrentScope()) onScopeDispose(stop);
}
