import { onScopeDispose, type Ref, shallowRef, watch } from 'vue';

import { Lru } from './lru';
import type { MdBlock } from './nodes';
import { parseMarkdown } from './parse';

/** Complete messages parsed, by their text: re-rendering one under virtualization parses nothing. */
const parsed = new Lru<string, MdBlock[]>(500);

/** `source`, complete, parsed once. */
export function completeBlocks(source: string): MdBlock[] {
  const cached = parsed.get(source);
  if (cached) return cached;
  const blocks = parseMarkdown(source);
  parsed.set(source, blocks);
  return blocks;
}

/**
 * The blocks of `source` (ADR 0003, streaming): a complete message is parsed once and cached by its
 * text; one still being written (`streaming`) is parsed again at most once per animation frame.
 * Call it in a component's setup.
 */
export function useMarkdown(
  source: () => string,
  streaming: () => boolean,
): Readonly<Ref<readonly MdBlock[]>> {
  const blocks = shallowRef<readonly MdBlock[]>([]);
  let frame: number | null = null;

  function cancel(): void {
    if (frame !== null) cancelAnimationFrame(frame);
    frame = null;
  }

  watch(
    [source, streaming],
    ([text, growing]) => {
      if (!growing) {
        cancel();
        blocks.value = completeBlocks(text);
        return;
      }
      if (blocks.value.length === 0) {
        blocks.value = parseMarkdown(text, { streaming: true });
        return;
      }
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        blocks.value = parseMarkdown(source(), { streaming: streaming() });
      });
    },
    { immediate: true },
  );
  onScopeDispose(cancel);
  return blocks;
}
