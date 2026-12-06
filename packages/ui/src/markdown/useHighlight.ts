import { getCurrentScope, onScopeDispose, type Ref, shallowRef, watch } from 'vue';

import { cachedHighlight, highlight, type HighlightedLine } from './highlight';

/**
 * The highlighted lines of a code block once it is complete (ADR 0003): null while it streams,
 * until Shiki has loaded, and for a language not highlighted, so the block shows plain text.
 * Highlighting runs once per language and code: a cached result shows at once. Call it in a
 * component's setup.
 */
export function useHighlight(
  code: () => string,
  lang: () => string | null,
  complete: () => boolean,
): Readonly<Ref<readonly HighlightedLine[] | null>> {
  const lines = shallowRef<readonly HighlightedLine[] | null>(null);
  let asked = 0;
  let gone = false;
  // A block unmounted before its turn (a row scrolled out of a long feed) is never highlighted.
  if (getCurrentScope()) {
    onScopeDispose(() => {
      gone = true;
    });
  }

  /** Highlights `text` off the render, keeping the result only if it is still the latest ask. */
  async function later(text: string, language: string | null, ask: number): Promise<void> {
    const found = await highlight(text, language, () => !gone && ask === asked);
    // Only the latest ask: the block may have changed meanwhile.
    if (ask === asked) lines.value = found;
  }

  watch(
    [code, lang, complete],
    ([text, language, done]) => {
      asked += 1;
      const ask = asked;
      if (!done) {
        lines.value = null;
        return;
      }
      lines.value = cachedHighlight(text, language);
      if (lines.value) return;
      void later(text, language, ask);
    },
    { immediate: true },
  );
  return lines;
}
