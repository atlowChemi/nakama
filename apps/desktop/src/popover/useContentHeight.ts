import { getCurrentScope, onScopeDispose, type ShallowRef, watch } from 'vue';

/**
 * The natural height of a panel that fills its window (see PopoverPanel): its header, notice and
 * footer as they are, plus the whole of its scrolling body's content (`data-panel-body`), which the
 * window may cut down to what fits, or leave room under. The content's own height, not the body's
 * `scrollHeight`, which never reads less than the body itself, so a window taller than its rows
 * would never shrink.
 */
export function naturalHeight(panel: HTMLElement): number {
  const body = panel.querySelector<HTMLElement>('[data-panel-body]');
  if (!body) return panel.offsetHeight;
  let content = 0;
  for (const child of body.children) {
    if (child instanceof HTMLElement) content += child.offsetHeight;
  }
  return panel.offsetHeight - body.clientHeight + content;
}

/**
 * Reports `panel`'s natural height to `report` whenever it changes (rows come and go, text
 * wraps), in whole pixels. The popover's window takes it, up to its limit (`popover_resize`).
 */
export function useContentHeight(
  panel: Readonly<ShallowRef<HTMLElement | null>>,
  report: (height: number) => void,
): void {
  let last = 0;
  function measure(): void {
    if (!panel.value) return;
    const height = Math.ceil(naturalHeight(panel.value));
    if (height > 0 && height !== last) {
      last = height;
      report(height);
    }
  }

  let resize: ResizeObserver | null = null;
  let mutation: MutationObserver | null = null;
  /** Watches the panel and each child of its body: the content's size is the children's. */
  function observe(element: HTMLElement): void {
    resize?.disconnect();
    if (typeof ResizeObserver === 'undefined') return;
    resize = new ResizeObserver(measure);
    resize.observe(element);
    const body = element.querySelector('[data-panel-body]');
    for (const child of body?.children ?? []) resize.observe(child);
  }

  const stop = watch(
    panel,
    (element) => {
      mutation?.disconnect();
      resize?.disconnect();
      if (!element) return;
      observe(element);
      measure();
      mutation = new MutationObserver(() => {
        observe(element);
        measure();
      });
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
}
