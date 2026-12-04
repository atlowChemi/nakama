import { onScopeDispose, type ShallowRef, shallowRef } from 'vue';

/** Whether the page is shown: false while the window is hidden or minimised. */
export function usePageVisible(): Readonly<ShallowRef<boolean>> {
  const visible = shallowRef(document.visibilityState === 'visible');
  const update = (): void => {
    visible.value = document.visibilityState === 'visible';
  };
  document.addEventListener('visibilitychange', update);
  onScopeDispose(() => {
    document.removeEventListener('visibilitychange', update);
  });
  return visible;
}
