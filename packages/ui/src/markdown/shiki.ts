/**
 * The highlighter (ADR 0003): Shiki core with the JavaScript regular-expression engine (no
 * WebAssembly), the CSS-variables theme mapped to our design tokens, and the 12 languages agents
 * use most. Imported dynamically by `highlight.ts` the first time a complete code block renders,
 * so startup never pays for it. Never import the `shiki` package or its bundles here: they pull in
 * every language and theme.
 */
import { createCssVariablesTheme, createHighlighterCoreSync } from '@shikijs/core';
import type { LanguageRegistration } from '@shikijs/core';
import { createJavaScriptRegexEngine } from '@shikijs/engine-javascript';
import bash from '@shikijs/langs/bash';
import css from '@shikijs/langs/css';
import diff from '@shikijs/langs/diff';
import go from '@shikijs/langs/go';
import html from '@shikijs/langs/html';
import javascript from '@shikijs/langs/javascript';
import json from '@shikijs/langs/json';
import python from '@shikijs/langs/python';
import rust from '@shikijs/langs/rust';
import sql from '@shikijs/langs/sql';
import typescript from '@shikijs/langs/typescript';
import yaml from '@shikijs/langs/yaml';

import type { HighlightedLine } from './highlight';

const THEME = 'nakama';

const highlighter = createHighlighterCoreSync({
  themes: [createCssVariablesTheme({ name: THEME, variablePrefix: '--shiki-' })],
  langs: [bash, css, diff, go, html, javascript, json, python, rust, sql, typescript, yaml],
  engine: createJavaScriptRegexEngine(),
});

/** Whether `lang` (a name or an alias) is loaded. */
export function loaded(lang: string): boolean {
  return highlighter.getLoadedLanguages().includes(lang);
}

/** Registers a language imported later (`@shikijs/langs/<name>`). */
export function register(registrations: readonly LanguageRegistration[]): void {
  highlighter.loadLanguageSync([...registrations]);
}

/** Lines longer than this stay one plain token: a minified file must not stall the page. */
const MAX_LINE_CHARS = 1000;
/** The most time spent on one line, in milliseconds; the rest of the line stays plain. */
const LINE_TIME_LIMIT_MS = 50;

/** `code` in `lang` as lines of tokens, each coloured by a CSS variable of the theme. */
export function tokenize(code: string, lang: string): HighlightedLine[] {
  const { tokens } = highlighter.codeToTokens(code, {
    lang,
    theme: THEME,
    tokenizeMaxLineLength: MAX_LINE_CHARS,
    tokenizeTimeLimit: LINE_TIME_LIMIT_MS,
  });
  return tokens.map((line) =>
    line.map((token) => ({
      text: token.content,
      color: token.color ?? null,
      italic: ((token.fontStyle ?? 0) & 1) !== 0,
      bold: ((token.fontStyle ?? 0) & 2) !== 0,
    })),
  );
}
