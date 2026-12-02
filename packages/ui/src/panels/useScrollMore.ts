import { getCurrentScope, onScopeDispose, type Ref, ref, type ShallowRef, watch } from 'vue';

/**
 * Whether `scroller` has more to show below what is in view, kept current as it scrolls and as
 * it or its content changes size: for a fade at the bottom edge that says the list goes on.
 */
export function useScrollMore(
  scroller: Readonly<ShallowRef<HTMLElement | null>>,
): Readonly<Ref<boolean>> {
  const more = ref(false);

  function measure(): void {
    const element = scroller.value;
    if (!element) return;
    // A pixel for rounding: scrolled to the end counts as the end.
    more.value = element.scrollHeight - element.scrollTop - element.clientHeight > 1;
  }

  let resize: ResizeObserver | null = null;
  let mutation: MutationObserver | null = null;
  const stop = watch(
    scroller,
    (element, _old, onCleanup) => {
      resize?.disconnect();
      mutation?.disconnect();
      if (!element) return;
      measure();
      element.addEventListener('scroll', measure, { passive: true });
      onCleanup(() => {
        element.removeEventListener('scroll', measure);
      });
      if (typeof ResizeObserver !== 'undefined') {
        resize = new ResizeObserver(measure);
        resize.observe(element);
      }
      // Rows added or removed change the content's height without resizing the scroller.
      mutation = new MutationObserver(measure);
      mutation.observe(element, { childList: true, subtree: true });
    },
    { immediate: true, flush: 'post' },
  );
  if (getCurrentScope()) {
    onScopeDispose(() => {
      stop();
      resize?.disconnect();
      mutation?.disconnect();
    });
  }
  return more;
}
