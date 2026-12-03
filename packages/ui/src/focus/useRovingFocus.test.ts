import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h, nextTick, ref, useTemplateRef } from 'vue';

import { useRovingFocus } from './useRovingFocus';

let wrapper: VueWrapper | null = null;

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
});

/** A list of rows, each with two buttons, and a button after the list. */
function render(
  names: string[],
  activate = vi.fn<(index: number) => void>(),
  emptied = vi.fn<() => void>(),
  keyed = false,
) {
  const items = ref(names);
  const List = defineComponent({
    setup() {
      const list = useTemplateRef<HTMLElement>('list');
      const roving = useRovingFocus(list, {
        rows: '[data-row]',
        onActivate: activate,
        onEmptied: emptied,
        ...(keyed ? { key: (row: HTMLElement) => row.dataset['name'] } : {}),
      });
      return () =>
        h('div', [
          h(
            'ul',
            {
              ref: 'list',
              onKeydown: roving.onKeydown,
              onFocusin: roving.onFocusin,
              onFocusout: roving.onFocusout,
            },
            items.value.map((name) =>
              h('li', { key: name }, [
                h('article', { 'data-row': '', 'data-name': name }, [
                  h('button', { type: 'button' }, `${name} one`),
                  h('button', { type: 'button' }, `${name} two`),
                ]),
              ]),
            ),
          ),
          h('button', { type: 'button', 'data-test': 'after' }, 'After'),
        ]);
    },
  });
  wrapper = mount(List, { attachTo: document.body });
  return { items, activate, emptied };
}

function rows(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>('[data-row]')];
}

/** What Tab reaches, in order: elements with tabIndex 0. */
function tabStops(): string[] {
  return [...document.querySelectorAll<HTMLElement>('article, button')]
    .filter((element) => element.tabIndex === 0)
    .map((element) => element.dataset['name'] ?? element.textContent ?? '');
}

function press(key: string): void {
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
}

describe('useRovingFocus', () => {
  it('gives the list one tab stop: the current row and its own controls', async () => {
    render(['a', 'b', 'c']);
    await nextTick();
    expect(tabStops()).toEqual(['a', 'a one', 'a two', 'After']);
  });

  it('moves between rows with the arrows, Home and End', async () => {
    render(['a', 'b', 'c']);
    await nextTick();
    rows()[0]!.focus();
    press('ArrowDown');
    expect(document.activeElement).toBe(rows()[1]);
    expect(tabStops()).toEqual(['b', 'b one', 'b two', 'After']);
    press('ArrowDown');
    press('ArrowDown');
    expect(document.activeElement).toBe(rows()[2]);
    press('Home');
    expect(document.activeElement).toBe(rows()[0]);
    press('ArrowUp');
    expect(document.activeElement).toBe(rows()[0]);
    press('End');
    expect(document.activeElement).toBe(rows()[2]);
  });

  it('moves between rows from a control inside one', async () => {
    render(['a', 'b']);
    await nextTick();
    rows()[0]!.querySelector('button')!.focus();
    press('ArrowDown');
    expect(document.activeElement).toBe(rows()[1]);
  });

  it('makes the row focus moved into current', async () => {
    render(['a', 'b', 'c']);
    await nextTick();
    rows()[2]!.querySelector('button')!.focus();
    expect(tabStops()).toEqual(['c', 'c one', 'c two', 'After']);
  });

  it('activates a row on Return, but not a control in it', async () => {
    const { activate } = render(['a', 'b']);
    await nextTick();
    rows()[1]!.focus();
    press('Enter');
    expect(activate).toHaveBeenCalledWith(1);
    rows()[1]!.querySelector('button')!.focus();
    press('Enter');
    expect(activate).toHaveBeenCalledTimes(1);
  });

  it('moves focus to the next row when the focused one goes', async () => {
    const { items } = render(['a', 'b', 'c']);
    await nextTick();
    rows()[1]!.focus();
    items.value = ['a', 'c'];
    await nextTick();
    // MutationObserver callbacks run as a microtask.
    await Promise.resolve();
    expect(document.activeElement).toBe(rows()[1]);
    expect(rows()[1]!.dataset['name']).toBe('c');
  });

  it('keeps the tab stop on the focused row when a row above it goes', async () => {
    const { items } = render(['a', 'b', 'c', 'd']);
    await nextTick();
    rows()[2]!.focus();
    items.value = ['b', 'c', 'd'];
    await nextTick();
    await Promise.resolve();
    expect(document.activeElement).toBe(rows()[1]);
    expect(tabStops()).toEqual(['c', 'c one', 'c two', 'After']);
    // And when one comes in above it.
    items.value = ['a', 'b', 'c', 'd'];
    await nextTick();
    await Promise.resolve();
    expect(tabStops()).toEqual(['c', 'c one', 'c two', 'After']);
    press('ArrowDown');
    expect(document.activeElement!.getAttribute('data-name')).toBe('d');
  });

  it('gives focus back to a focused row that moved, when rows have a key', async () => {
    const { items } = render(['a', 'b', 'c'], undefined, undefined, true);
    await nextTick();
    rows()[1]!.focus();
    // Moving the row takes it out of the document for a moment, which drops its focus in a
    // browser (not in happy-dom, so drop it here).
    rows()[1]!.blur();
    items.value = ['b', 'c', 'a'];
    await nextTick();
    await Promise.resolve();
    expect(document.activeElement?.getAttribute('data-name')).toBe('b');
    expect(tabStops()).toEqual(['b', 'b one', 'b two', 'After']);
    // A keyed row that goes still hands focus to the row in its place.
    items.value = ['c', 'a'];
    await nextTick();
    await Promise.resolve();
    expect(document.activeElement?.getAttribute('data-name')).toBe('c');
  });

  it('moves focus to the new last row, or says when none is left', async () => {
    const { items, emptied } = render(['a', 'b']);
    await nextTick();
    rows()[1]!.focus();
    items.value = ['a'];
    await nextTick();
    await Promise.resolve();
    expect(document.activeElement).toBe(rows()[0]);
    items.value = [];
    await nextTick();
    await Promise.resolve();
    expect(emptied).toHaveBeenCalledTimes(1);
  });

  it('leaves focus alone when it is outside the list', async () => {
    const { items, emptied } = render(['a', 'b']);
    await nextTick();
    rows()[0]!.focus();
    const after = document.querySelector<HTMLElement>('[data-test="after"]')!;
    after.focus();
    rows()[0]!.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: after }));
    items.value = ['b'];
    await nextTick();
    await Promise.resolve();
    expect(document.activeElement).toBe(after);
    expect(emptied).not.toHaveBeenCalled();
  });
});
