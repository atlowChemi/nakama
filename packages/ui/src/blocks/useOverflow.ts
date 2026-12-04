import { onScopeDispose, type Ref, ref, watch } from 'vue';

/**
 * Whether `element` has more content than it shows (it scrolls vertically, or with `inline`, its
 * line is cut short sideways), kept up to date as it or its content resizes. False until the
 * element is mounted, and where ResizeObserver is missing. Call it in a component's setup.
 */
export function useOverflow(
  element: Readonly<Ref<HTMLElement | null>>,
  axis: 'block' | 'inline' = 'block',
): Readonly<Ref<boolean>> {
  const overflowing = ref(false);
  const measure = (target: HTMLElement) => {
    overflowing.value =
      axis === 'block'
        ? target.scrollHeight > target.clientHeight + 1
        : target.scrollWidth > target.clientWidth + 1;
  };
  let observer: ResizeObserver | null = null;
  const stop = watch(
    element,
    (target) => {
      observer?.disconnect();
      observer = null;
      if (!target) {
        overflowing.value = false;
        return;
      }
      measure(target);
      if (typeof ResizeObserver === 'undefined') return;
      observer = new ResizeObserver(() => {
        measure(target);
      });
      observer.observe(target);
      // The content's own box changes size when the text wraps differently.
      for (const child of target.children) observer.observe(child);
    },
    { immediate: true, flush: 'post' },
  );
  onScopeDispose(() => {
    stop();
    observer?.disconnect();
  });
  return overflowing;
}
