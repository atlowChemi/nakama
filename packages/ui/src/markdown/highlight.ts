/**
 * Highlighting complete code blocks (ADR 0003): Shiki is loaded on first use, each block is
 * highlighted once, and results are cached by language and code, so scrolling back, re-mounting
 * under virtualization and the same snippet twice never highlight again.
 */
import type { LanguageRegistration } from '@shikijs/core';

import { Lru } from './lru';

/** One token of a highlighted line. `color` is a CSS variable of the theme, or null. */
export interface HighlightedToken {
  readonly text: string;
  readonly color: string | null;
  readonly italic: boolean;
  readonly bold: boolean;
}

/** One line of highlighted code. */
export type HighlightedLine = readonly HighlightedToken[];

/** The 12 languages loaded with the highlighter, by every name agents give them. */
const BUILT_IN: Readonly<Record<string, string>> = {
  bash: 'bash',
  sh: 'bash',
  shell: 'bash',
  shellscript: 'bash',
  zsh: 'bash',
  console: 'bash',
  css: 'css',
  diff: 'diff',
  patch: 'diff',
  go: 'go',
  golang: 'go',
  html: 'html',
  htm: 'html',
  xml: 'html',
  svg: 'html',
  javascript: 'javascript',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  json: 'json',
  jsonc: 'json',
  jsonl: 'json',
  python: 'python',
  py: 'python',
  rust: 'rust',
  rs: 'rust',
  sql: 'sql',
  typescript: 'typescript',
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  yaml: 'yaml',
  yml: 'yaml',
};

type Grammar = () => Promise<{ default: LanguageRegistration[] }>;

/** Other languages, each its own chunk, registered when first needed. */
const LATER: Readonly<Record<string, Grammar>> = {
  c: () => import('@shikijs/langs/c'),
  cpp: () => import('@shikijs/langs/cpp'),
  csharp: () => import('@shikijs/langs/csharp'),
  dockerfile: () => import('@shikijs/langs/dockerfile'),
  graphql: () => import('@shikijs/langs/graphql'),
  java: () => import('@shikijs/langs/java'),
  jsx: () => import('@shikijs/langs/jsx'),
  kotlin: () => import('@shikijs/langs/kotlin'),
  lua: () => import('@shikijs/langs/lua'),
  make: () => import('@shikijs/langs/make'),
  markdown: () => import('@shikijs/langs/markdown'),
  php: () => import('@shikijs/langs/php'),
  ruby: () => import('@shikijs/langs/ruby'),
  scala: () => import('@shikijs/langs/scala'),
  swift: () => import('@shikijs/langs/swift'),
  toml: () => import('@shikijs/langs/toml'),
  tsx: () => import('@shikijs/langs/tsx'),
  vue: () => import('@shikijs/langs/vue'),
};

/** Names agents use for the languages above. */
const LATER_ALIASES: Readonly<Record<string, string>> = {
  'c++': 'cpp',
  cs: 'csharp',
  docker: 'dockerfile',
  kt: 'kotlin',
  makefile: 'make',
  md: 'markdown',
  rb: 'ruby',
};

/** The language a fence names, as the highlighter knows it; null when it is not highlighted. */
export function languageOf(lang: string | null): string | null {
  if (!lang) return null;
  const name = lang.toLowerCase();
  return BUILT_IN[name] ?? LATER_ALIASES[name] ?? (name in LATER ? name : null);
}

type Shiki = typeof import('./shiki');

let shiki: Promise<Shiki> | null = null;
const registering = new Map<string, Promise<void>>();
const cache = new Lru<string, readonly HighlightedLine[]>(300);

function cacheKey(lang: string, code: string): string {
  return `${lang}\u0000${code}`;
}

/** What is cached for `code` in `lang`, without loading anything. */
export function cachedHighlight(
  code: string,
  lang: string | null,
): readonly HighlightedLine[] | null {
  const name = languageOf(lang);
  return name ? (cache.get(cacheKey(name, code)) ?? null) : null;
}

/**
 * `code` highlighted as `lang`: lines of tokens, or null when the language is not highlighted or
 * highlighting failed (the block stays plain).
 */
export async function highlight(
  code: string,
  lang: string | null,
): Promise<readonly HighlightedLine[] | null> {
  const name = languageOf(lang);
  if (!name) return null;
  const key = cacheKey(name, code);
  const cached = cache.get(key);
  if (cached) return cached;
  try {
    shiki ??= import('./shiki');
    const module = await shiki;
    if (!module.loaded(name)) {
      const grammar = LATER[name];
      if (!grammar) return null;
      let pending = registering.get(name);
      if (!pending) {
        pending = (async () => {
          const loaded = await grammar();
          module.register(loaded.default);
        })();
        registering.set(name, pending);
      }
      await pending;
    }
    const lines = module.tokenize(code, name);
    cache.set(key, lines);
    return lines;
  } catch {
    return null;
  }
}
