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

/** Tools whose one-line summary is code, and its language: a shell command. */
const COMMAND_LANGUAGE: Readonly<Record<string, string>> = {
  Bash: 'bash',
};

/**
 * The language of a tool call's command, by the tool's name, for highlighting it: `bash` for
 * `Bash`; null for a tool whose summary is a path, a pattern or words, which stay plain.
 */
export function commandLanguage(tool: string | null | undefined): string | null {
  const name = tool?.trim();
  return name ? (COMMAND_LANGUAGE[name] ?? null) : null;
}

type Shiki = typeof import('./shiki');

let shiki: Promise<Shiki> | null = null;
const registering = new Map<string, Promise<void>>();
const cache = new Lru<string, readonly HighlightedLine[]>(300);

/** Blocks larger than this stay plain: highlighting runs on the page's main thread. */
export const MAX_HIGHLIGHT_CHARS = 100_000;
export const MAX_HIGHLIGHT_LINES = 2000;

/** Whether `code` is small enough to highlight. */
export function highlightable(code: string): boolean {
  if (code.length > MAX_HIGHLIGHT_CHARS) return false;
  let lines = 1;
  for (let at = code.indexOf('\n'); at !== -1; at = code.indexOf('\n', at + 1)) {
    lines += 1;
    if (lines > MAX_HIGHLIGHT_LINES) return false;
  }
  return true;
}

/** A block waiting for its task: `start` when its turn comes, `drop` when it is no longer wanted. */
interface Turn {
  readonly wanted: () => boolean;
  readonly start: () => void;
  readonly drop: () => void;
}

/** The blocks waiting to be highlighted, oldest first. */
const turns: Turn[] = [];
let pumping = false;

/**
 * Starts the next block still wanted, then waits a task before the next: blocks are highlighted
 * one per task, so the page paints between them. Blocks no longer wanted (a row scrolled away
 * and unmounted, a block changed meanwhile) are dropped at once, without a task of their own.
 */
function pump(): void {
  let next = turns.shift();
  while (next && !next.wanted()) {
    next.drop();
    next = turns.shift();
  }
  if (!next) {
    pumping = false;
    return;
  }
  next.start();
  setTimeout(pump, 0);
}

/**
 * Resolves true in a task of its own, after every block queued before that is still wanted; false
 * if `wanted` says no by then.
 */
function ownTask(wanted: () => boolean): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    turns.push({
      wanted,
      start: () => {
        resolve(true);
      },
      drop: () => {
        resolve(false);
      },
    });
    if (!pumping) {
      pumping = true;
      setTimeout(pump, 0);
    }
  });
}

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
 * `code` highlighted as `lang`: lines of tokens, or null when the language is not highlighted,
 * highlighting failed (the block stays plain), or `wanted` said no by the block's turn (it went).
 */
export async function highlight(
  code: string,
  lang: string | null,
  wanted: () => boolean = () => true,
): Promise<readonly HighlightedLine[] | null> {
  const name = languageOf(lang);
  if (!name || !highlightable(code)) return null;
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
    if (!(await ownTask(wanted))) return null;
    // The same block may have been highlighted while this one waited.
    const done = cache.get(key);
    if (done) return done;
    const lines = module.tokenize(code, name);
    cache.set(key, lines);
    return lines;
  } catch {
    return null;
  }
}
