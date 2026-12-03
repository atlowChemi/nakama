import { describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';

import { cachedHighlight, highlight, languageOf } from './highlight';
import type * as Shiki from './shiki';
import { useHighlight } from './useHighlight';

const tokenize = vi.hoisted(() =>
  vi.fn<(typeof Shiki)['tokenize']>((code) =>
    code
      .split('\n')
      .map((text) => [{ text, color: 'var(--shiki-token-keyword)', italic: false, bold: false }]),
  ),
);

// The real highlighter is exercised by the stories in WebKit; here only how often it runs.
vi.mock('./shiki', () => ({
  loaded: (lang: string) => ['typescript', 'rust', 'bash'].includes(lang),
  register: vi.fn<(typeof Shiki)['register']>(),
  tokenize,
}));

describe('languageOf', () => {
  it('knows the built-in languages by their usual names', () => {
    expect(languageOf('ts')).toBe('typescript');
    expect(languageOf('RS')).toBe('rust');
    expect(languageOf('sh')).toBe('bash');
    expect(languageOf('toml')).toBe('toml');
    expect(languageOf('kt')).toBe('kotlin');
  });

  it('leaves unknown languages plain', () => {
    expect(languageOf('brainfuck')).toBeNull();
    expect(languageOf(null)).toBeNull();
    expect(languageOf('')).toBeNull();
  });
});

describe('highlight', () => {
  it('highlights each language and code once', async () => {
    tokenize.mockClear();
    const first = await highlight('let a = 1;', 'ts');
    const again = await highlight('let a = 1;', 'typescript');
    expect(again).toBe(first);
    expect(tokenize).toHaveBeenCalledTimes(1);
    expect(cachedHighlight('let a = 1;', 'ts')).toBe(first);
    await highlight('let a = 1;', 'rust');
    expect(tokenize).toHaveBeenCalledTimes(2);
  });

  it('leaves an unknown language plain without loading anything', async () => {
    tokenize.mockClear();
    expect(await highlight('+[-->]', 'brainfuck')).toBeNull();
    expect(tokenize).not.toHaveBeenCalled();
  });
});

describe('useHighlight', () => {
  it('highlights only once the block is complete, and only once', async () => {
    tokenize.mockClear();
    const code = ref('echo one');
    const complete = ref(false);
    const lines = useHighlight(
      () => code.value,
      () => 'bash',
      () => complete.value,
    );
    code.value = 'echo one\necho two';
    await nextTick();
    expect(lines.value).toBeNull();
    expect(tokenize).not.toHaveBeenCalled();

    complete.value = true;
    await vi.waitFor(() => {
      expect(lines.value).toHaveLength(2);
    });
    expect(tokenize).toHaveBeenCalledTimes(1);

    // The same block again (re-mounted under virtualization) is cached.
    const remounted = useHighlight(
      () => 'echo one\necho two',
      () => 'bash',
      () => true,
    );
    expect(remounted.value).toHaveLength(2);
    expect(tokenize).toHaveBeenCalledTimes(1);
  });
});
