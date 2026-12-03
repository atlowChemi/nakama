import { nextTick, type Ref, watch } from 'vue';

/**
 * When the focused item of `group` goes (it is no longer in `ids`), focus moves to the item now in
 * its place, else the last one, rather than falling to the page (WCAG 2.4.3): a filter chip that
 * goes at zero while it has focus, say. Items are `group`'s buttons, in the order of `ids`, each
 * with its id as `data-id`. Call it in a component's setup.
 */
export function useFocusInPlace(
  group: Readonly<Ref<HTMLElement | null>>,
  ids: () => readonly string[],
): void {
  watch(
    ids,
    async (now) => {
      const buttons = [...(group.value?.querySelectorAll<HTMLElement>('[data-id]') ?? [])];
      const index = buttons.findIndex((button) => button === document.activeElement);
      const focused = buttons[index]?.dataset['id'];
      if (focused === undefined || now.includes(focused)) return;
      await nextTick();
      const after = [...(group.value?.querySelectorAll<HTMLElement>('[data-id]') ?? [])];
      after[Math.min(index, after.length - 1)]?.focus();
    },
    // Before the DOM changes: the focused chip is still there to find.
    { flush: 'pre' },
  );
}
