import { mount } from '@vue/test-utils';
import { describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';

import CodeBlock from '../blocks/CodeBlock.vue';
import CodeLine from '../blocks/CodeLine.vue';
import ToolCallRow from '../conversation/ToolCallRow.vue';
import {
  cachedHighlight,
  commandLanguage,
  highlight,
  highlightable,
  languageOf,
  MAX_HIGHLIGHT_CHARS,
  MAX_HIGHLIGHT_LINES,
} from './highlight';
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

  it('leaves a block too large to highlight on the main thread plain', async () => {
    tokenize.mockClear();
    const tall = 'x\n'.repeat(MAX_HIGHLIGHT_LINES);
    const wide = 'x'.repeat(MAX_HIGHLIGHT_CHARS + 1);
    expect(highlightable('x\n'.repeat(MAX_HIGHLIGHT_LINES - 1))).toBe(true);
    expect(highlightable(tall)).toBe(false);
    expect(highlightable(wide)).toBe(false);
    expect(await highlight(tall, 'ts')).toBeNull();
    expect(await highlight(wide, 'ts')).toBeNull();
    expect(tokenize).not.toHaveBeenCalled();
  });

  it('highlights one block per task, so the page paints between them', async () => {
    tokenize.mockClear();
    let tasks = 0;
    const counting = setInterval(() => {
      tasks += 1;
    }, 0);
    const seen: number[] = [];
    const once = (code: string) => {
      seen.push(tasks);
      return [[{ text: code, color: null, italic: false, bold: false }]];
    };
    tokenize.mockImplementationOnce(once).mockImplementationOnce(once).mockImplementationOnce(once);
    await Promise.all([highlight('a', 'ts'), highlight('b', 'ts'), highlight('c', 'ts')]);
    clearInterval(counting);
    expect(seen).toHaveLength(3);
    expect(new Set(seen).size).toBe(3);
  });

  it('skips a block no longer wanted by its turn, neither tokenizing nor caching it', async () => {
    tokenize.mockClear();
    await expect(highlight('echo unwanted', 'bash', () => false)).resolves.toBeNull();
    expect(tokenize).not.toHaveBeenCalled();
    expect(cachedHighlight('echo unwanted', 'bash')).toBeNull();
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

describe('commandLanguage', () => {
  it('reads a Bash call’s summary as a shell command', () => {
    expect(commandLanguage('Bash')).toBe('bash');
    expect(commandLanguage(' Bash ')).toBe('bash');
  });

  it('leaves paths, patterns and unknown tools plain', () => {
    for (const tool of ['Edit', 'Read', 'Grep', 'WebFetch', 'bash', '', null, undefined]) {
      expect(commandLanguage(tool)).toBeNull();
    }
  });
});

/** The coloured spans in `element`. */
function tokens(element: Element): string[] {
  return [...element.querySelectorAll('span[style]')].map((span) => span.textContent);
}

describe('highlighted commands (CNV-7)', () => {
  it('shows a CodeBlock plain at first, then coloured, with the same text', async () => {
    const view = mount(CodeBlock, { props: { code: 'echo block-first', lang: 'bash' } });
    const pre = view.find<HTMLElement>('pre');
    expect(pre.text()).toBe('echo block-first');

    await vi.waitFor(() => {
      expect(pre.attributes('data-highlighted')).toBe('true');
    });
    expect(tokens(pre.element)).toEqual(['echo block-first']);
    expect(pre.text()).toBe('echo block-first');
    view.unmount();
  });

  it('leaves a CodeBlock or CodeLine without a language plain, loading nothing', async () => {
    tokenize.mockClear();
    const block = mount(CodeBlock, { props: { code: 'src/plain.rs' } });
    const line = mount(CodeLine, { props: { code: 'src/plain.rs' } });
    // A block queued after them is highlighted only once everything queued before it ran.
    const sentinel = mount(CodeBlock, { props: { code: 'echo after-plain', lang: 'bash' } });
    await vi.waitFor(() => {
      expect(sentinel.find('pre').attributes('data-highlighted')).toBe('true');
    });
    expect(tokenize.mock.calls.map(([code]) => code)).toEqual(['echo after-plain']);
    expect(tokens(block.find<HTMLElement>('pre').element)).toEqual([]);
    expect(block.find('pre').attributes('data-highlighted')).toBeUndefined();
    expect(line.find('code').attributes('data-highlighted')).toBeUndefined();
    block.unmount();
    line.unmount();
    sentinel.unmount();
  });

  it('never highlights rows unmounted before their turn (a long feed scrolled past)', async () => {
    tokenize.mockClear();
    const gone = Array.from({ length: 5 }, (_, index) =>
      mount(ToolCallRow, {
        props: {
          name: 'Bash',
          detail: `echo scrolled-past-${index}`,
          lang: 'bash',
          state: 'succeeded',
          expanded: false,
        },
      }),
    );
    for (const row of gone) row.unmount();
    const shown = mount(CodeBlock, { props: { code: 'echo still-shown', lang: 'bash' } });
    await vi.waitFor(() => {
      expect(shown.find('pre').attributes('data-highlighted')).toBe('true');
    });
    expect(tokenize.mock.calls.map(([code]) => code)).toEqual(['echo still-shown']);
    expect(cachedHighlight('echo scrolled-past-0', 'bash')).toBeNull();
    shown.unmount();
  });

  it('colours a CodeLine’s command and keeps it on its element', async () => {
    const view = mount(CodeLine, { props: { code: 'echo line-only', lang: 'bash' } });
    const code = view.find<HTMLElement>('[data-test="code-line"]');
    await vi.waitFor(() => {
      expect(code.attributes('data-highlighted')).toBe('true');
    });
    expect(tokens(code.element)).toEqual(['echo line-only']);
    view.unmount();
  });

  it('colours a tool call’s command, never its output', async () => {
    const view = mount(ToolCallRow, {
      props: {
        name: 'Bash',
        detail: 'echo row-only',
        lang: 'bash',
        state: 'succeeded',
        output: 'row-only',
        expanded: true,
      },
    });
    const detail = view.find<HTMLElement>('.tool-call-detail');
    await vi.waitFor(() => {
      expect(detail.attributes('data-highlighted')).toBe('true');
    });
    expect(tokens(detail.element)).toEqual(['echo row-only']);
    expect(detail.text()).toBe('echo row-only');
    expect(tokens(view.find<HTMLElement>('.tool-call-output').element)).toEqual([]);
    expect(view.find('.tool-call-output').text()).toBe('row-only');
    view.unmount();
  });
});
