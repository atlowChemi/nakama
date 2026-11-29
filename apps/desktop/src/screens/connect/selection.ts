import { computed, type ComputedRef, type Ref, ref, shallowRef, watch } from 'vue';

import type { Review, ReviewAction, ReviewFile } from '../../bindings';
import { type DiffItem, diffItems } from './review';

export interface FileSelection {
  /** The index of the file whose diff shows. */
  readonly selected: Readonly<Ref<number>>;
  readonly file: ComputedRef<ReviewFile | null>;
  readonly select: (index: number) => void;
}

/** Which file of `review` shows its diff: the first, until the user picks another. */
export function useFileSelection(review: Readonly<Ref<Review | null>>): FileSelection {
  const selected = ref(0);
  // A new preview (after a file changed) may list other files: start again from the first.
  watch(
    () => review.value?.id,
    () => {
      selected.value = 0;
    },
  );
  const file = computed(() => review.value?.files[selected.value] ?? null);
  return {
    selected,
    file,
    select: (index) => {
      selected.value = index;
    },
  };
}

export interface Unfold {
  readonly items: ComputedRef<DiffItem[]>;
  /** Shows or hides the lines of the fold at row `index`. */
  readonly toggle: (index: number) => void;
}

/** A file's diff rows, with the folds the user opened. */
export function useUnfold(action: () => ReviewAction, file: () => ReviewFile): Unfold {
  const unfolded = shallowRef<ReadonlySet<number>>(new Set());
  return {
    items: computed(() => diffItems(action(), file(), unfolded.value)),
    toggle: (index) => {
      const next = new Set(unfolded.value);
      if (!next.delete(index)) next.add(index);
      unfolded.value = next;
    },
  };
}

export interface Expanded {
  /** Whether the item `key` is open. */
  readonly isOpen: (key: string) => boolean;
  readonly toggle: (key: string) => void;
}

/** Which items of a list are open (the Disconnect dialog's per-file diffs); all start closed. */
export function useExpanded(): Expanded {
  const open = shallowRef<ReadonlySet<string>>(new Set());
  return {
    isOpen: (key) => open.value.has(key),
    toggle: (key) => {
      const next = new Set(open.value);
      if (!next.delete(key)) next.add(key);
      open.value = next;
    },
  };
}
