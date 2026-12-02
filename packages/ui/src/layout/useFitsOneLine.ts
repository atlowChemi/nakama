import { getCurrentScope, onScopeDispose, type Ref, ref, type ShallowRef, watch } from 'vue';

/**
 * Whether `content`, laid out on one line at its natural width (`width: max-content`, kept out of
 * sight), fits the width of `box`, kept current as either changes size. True until both are
 * measured, and where nothing has a size (a test without layout).
 *
 * For a choice between showing things on one line and something shorter in their place: measure a
 * hidden copy of the one-line version, so the answer does not depend on which one is shown.
 */
export function useFitsOneLine(
  content: Readonly<ShallowRef<HTMLElement | null>>,
  box: Readonly<ShallowRef<HTMLElement | null>>,
): Readonly<Ref<boolean>> {
  const fits = ref(true);

  function measure(): void {
    if (!content.value || !box.value) return;
    const needed = content.value.getBoundingClientRect().width;
    const room = box.value.clientWidth;
    // Half a pixel for rounding: a line that fits exactly fits.
    fits.value = room === 0 || needed <= room + 0.5;
  }

  let observer: ResizeObserver | null = null;
  const stop = watch(
    [content, box],
    ([measured, container]) => {
      observer?.disconnect();
      observer = null;
      if (!measured || !container) return;
      measure();
      if (typeof ResizeObserver === 'undefined') return;
      observer = new ResizeObserver(measure);
      observer.observe(measured);
      observer.observe(container);
    },
    { immediate: true, flush: 'post' },
  );
  if (getCurrentScope()) {
    onScopeDispose(() => {
      stop();
      observer?.disconnect();
    });
  }
  return fits;
}
