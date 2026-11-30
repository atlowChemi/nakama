import type { Directive } from 'vue';

/**
 * `v-truncated-title="text"`: a native tooltip with the full `text`, only while the element cuts
 * it off with an ellipsis. Checked when the pointer enters the element, which is when a tooltip
 * can show, so it follows resizes and text changes without measuring anything until then. An
 * element that shows all of its text has no `title`, so screen readers do not hear it twice.
 */

/** Whether `element` cuts its text off: its content is wider than its box. */
export function isTruncated(element: HTMLElement): boolean {
  return element.scrollWidth > element.clientWidth;
}

interface State {
  text: string;
  readonly check: () => void;
}

const states = new WeakMap<HTMLElement, State>();

function apply(element: HTMLElement, text: string): void {
  if (isTruncated(element)) element.title = text;
  else element.removeAttribute('title');
}

export const vTruncatedTitle: Directive<HTMLElement, string> = {
  mounted(element, { value }) {
    const state: State = {
      text: value,
      check: () => {
        apply(element, state.text);
      },
    };
    states.set(element, state);
    element.addEventListener('pointerenter', state.check);
  },
  updated(element, { value }) {
    const state = states.get(element);
    if (!state) return;
    state.text = value;
    // A tooltip already set shows the new text; one not set waits for the pointer.
    if (element.hasAttribute('title')) apply(element, value);
  },
  beforeUnmount(element) {
    const state = states.get(element);
    if (state) element.removeEventListener('pointerenter', state.check);
    states.delete(element);
  },
};
