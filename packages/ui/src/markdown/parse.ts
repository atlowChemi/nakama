/**
 * The one adapter to the markdown parser (ADR 0003): markdown-it's tokens become our own
 * {@link MdBlock} tree. Nothing else imports markdown-it, and no HTML string is ever built: raw
 * HTML stays text (`html: false`), and every link passes {@link allowedHref}.
 */
import MarkdownIt, { type Token } from 'markdown-it';

import { allowedHref } from './links';
import type { MdAlign, MdBlock, MdInline, MdListItem } from './nodes';

const md = new MarkdownIt({ html: false, linkify: true, typographer: false });

/** Options for {@link parseMarkdown}. */
export interface ParseOptions {
  /**
   * The message is still being written: a last line that holds only block markers is left out
   * until more arrives, and an unclosed code fence is not complete.
   */
  readonly streaming?: boolean;
}

/** `source`, parsed into blocks. */
export function parseMarkdown(source: string, options: ParseOptions = {}): MdBlock[] {
  const streaming = options.streaming ?? false;
  const text = streaming ? withoutTrailingMarkers(source) : source;
  const tokens = md.parse(text, {});
  const lines = text.split('\n');
  const reader = new Reader(tokens, lines, streaming);
  return reader.blocks(null);
}

/** One `>` marker that opens a line inside a block quote, after any indent (a list's, say). */
const QUOTE_MARKER = /^\s*>[ \t]?/u;

/**
 * `line` without the `depth` quote markers it starts with, inside `depth` block quotes; null when
 * it has fewer, so it is not in those quotes.
 */
function unquoted(line: string, depth: number): string | null {
  let rest = line;
  for (let level = 0; level < depth; level += 1) {
    const marker = QUOTE_MARKER.exec(rest);
    if (!marker) return null;
    rest = rest.slice(marker[0].length);
  }
  return rest;
}

/** Only block markers: `#`, `-`, `*`, `+`, `>`, a list number, or a run of `=` or `-`. */
const MARKERS_ONLY = /^\s*(?:#{1,6}|[-*+]|>+|\d{1,9}[.)]|=+|-+)\s*$/u;

/**
 * `source` without its last line when that line holds only block markers (ADR 0003, streaming): an
 * empty heading or list item would flash, and a `-` would briefly turn the line above into a
 * heading.
 */
export function withoutTrailingMarkers(source: string): string {
  const end = source.lastIndexOf('\n');
  const last = source.slice(end + 1);
  return MARKERS_ONLY.test(last) ? source.slice(0, Math.max(0, end)) : source;
}

/** The token's closing type for an `_open` type. */
function closing(type: string): string {
  return type.replace(/_open$/u, '_close');
}

class Reader {
  private at = 0;
  /** How many block quotes the token being read is in. */
  private quotes = 0;

  constructor(
    private readonly tokens: readonly Token[],
    private readonly lines: readonly string[],
    private readonly streaming: boolean,
  ) {}

  /** Blocks up to the token `until` (a closing type), or to the end. */
  blocks(until: string | null): MdBlock[] {
    const out: MdBlock[] = [];
    while (this.at < this.tokens.length) {
      const token = this.tokens[this.at];
      if (!token) break;
      if (until !== null && token.type === until) {
        this.at += 1;
        return out;
      }
      const block = this.block(token);
      if (block) out.push(block);
    }
    return out;
  }

  /** A key that stays while the message grows: the block's kind and first source line. */
  private key(token: Token, kind: string): string {
    return `${kind}:${token.map?.[0] ?? `@${this.at}`}`;
  }

  private block(token: Token): MdBlock | null {
    const key = this.key(token, token.type);
    this.at += 1;
    switch (token.type) {
      case 'paragraph_open': {
        const children = this.inlineUntil('paragraph_close');
        return { type: 'paragraph', key, tight: token.hidden, children };
      }
      case 'heading_open': {
        const level = Number(token.tag.slice(1));
        const children = this.inlineUntil('heading_close');
        return { type: 'heading', key, level: headingLevel(level), children };
      }
      case 'fence':
        return {
          type: 'code',
          key,
          lang: language(token.info),
          code: token.content,
          complete: !this.streaming || this.fenceClosed(token),
        };
      case 'code_block':
        return { type: 'code', key, lang: null, code: token.content, complete: true };
      case 'bullet_list_open':
      case 'ordered_list_open':
        return this.list(token, key);
      case 'blockquote_open': {
        this.quotes += 1;
        const children = this.blocks('blockquote_close');
        this.quotes -= 1;
        return { type: 'quote', key, children };
      }
      case 'table_open':
        return this.table(key);
      case 'hr':
        return { type: 'rule', key };
      case 'inline':
        return { type: 'paragraph', key, tight: true, children: inlines(token.children ?? []) };
      default:
        return this.unknown(token, key);
    }
  }

  /** An unknown block, raw HTML included: its text, as text. Its nested tokens are skipped. */
  private unknown(token: Token, key: string): MdBlock | null {
    if (token.nesting === 1) {
      const until = closing(token.type);
      let depth = 1;
      const parts: string[] = [];
      while (this.at < this.tokens.length && depth > 0) {
        const next = this.tokens[this.at];
        this.at += 1;
        if (!next) break;
        if (next.type === token.type) depth += 1;
        else if (next.type === until) depth -= 1;
        else if (next.content) parts.push(next.content);
      }
      return parts.length > 0 ? { type: 'text', key, text: parts.join('\n') } : null;
    }
    if (token.nesting === -1) return null;
    return token.content ? { type: 'text', key, text: token.content } : null;
  }

  /**
   * Whether a fence's closing marker was written: its last line, inside the quote markers of the
   * quotes the fence is in and no more, is a run of the opening's character at least as long, and
   * nothing else (a closing fence takes no info string, so ```` ```ts ```` there opens nothing and
   * closes nothing; nor does `> ```` in a fence that is not in a quote, which is the fence's text).
   */
  private fenceClosed(token: Token): boolean {
    const [start, end] = token.map ?? [0, 0];
    if (end - start < 2) return false;
    const last = unquoted(this.lines[end - 1] ?? '', this.quotes)?.trim();
    if (last === undefined) return false;
    const char = token.markup.charAt(0);
    if (last.length < token.markup.length) return false;
    return last === char.repeat(last.length);
  }

  private inlineUntil(until: string): MdInline[] {
    const out: MdInline[] = [];
    while (this.at < this.tokens.length) {
      const token = this.tokens[this.at];
      this.at += 1;
      if (!token || token.type === until) break;
      if (token.type === 'inline') out.push(...inlines(token.children ?? []));
    }
    return out;
  }

  private list(open: Token, key: string): MdBlock {
    const ordered = open.type === 'ordered_list_open';
    const until = closing(open.type);
    const startAttr = attr(open, 'start');
    const items: MdListItem[] = [];
    while (this.at < this.tokens.length) {
      const token = this.tokens[this.at];
      if (!token) break;
      this.at += 1;
      if (token.type === until) break;
      if (token.type !== 'list_item_open') continue;
      const itemKey = this.key(token, 'item');
      const children = this.blocks('list_item_close');
      items.push(taskItem(itemKey, children));
    }
    return {
      type: 'list',
      key,
      ordered,
      start: ordered ? Number(startAttr ?? 1) : null,
      items,
    };
  }

  private table(key: string): MdBlock {
    const align: MdAlign[] = [];
    const head: MdInline[][] = [];
    const rows: MdInline[][][] = [];
    let row: MdInline[][] | null = null;
    let inHead = false;
    while (this.at < this.tokens.length) {
      const token = this.tokens[this.at];
      if (!token) break;
      this.at += 1;
      switch (token.type) {
        case 'table_close':
          return { type: 'table', key, align, head, rows };
        case 'thead_open':
          inHead = true;
          break;
        case 'thead_close':
          inHead = false;
          break;
        case 'tr_open':
          row = [];
          break;
        case 'tr_close':
          if (row && !inHead) rows.push(row);
          row = null;
          break;
        case 'th_open':
          align.push(alignment(attr(token, 'style')));
          head.push(this.inlineUntil('th_close'));
          break;
        case 'td_open':
          row?.push(this.inlineUntil('td_close'));
          break;
        default:
          break;
      }
    }
    return { type: 'table', key, align, head, rows };
  }
}

/** A token's attribute as text. */
function attr(token: Token, name: string): string | null {
  const value = token.attrGet(name);
  return value === null ? null : String(value);
}

const LEVELS = [1, 2, 3, 4, 5, 6] as const;

function headingLevel(level: number): (typeof LEVELS)[number] {
  return LEVELS[Math.min(Math.max(level, 1), 6) - 1] ?? 1;
}

/** A fence's language: its info string's first word, lower-cased. */
function language(info: string): string | null {
  const word = info.trim().split(/\s+/u)[0]?.toLowerCase() ?? '';
  return word === '' ? null : word;
}

function alignment(style: string | null): MdAlign {
  if (style?.includes('left')) return 'left';
  if (style?.includes('center')) return 'center';
  if (style?.includes('right')) return 'right';
  return null;
}

const TASK = /^\[([ xX])\]\s+/u;

/** A list item, read as a task-list item when its first text starts with `[ ]` or `[x]`. */
function taskItem(key: string, children: MdBlock[]): MdListItem {
  const first = children[0];
  if (first?.type !== 'paragraph') return { key, task: null, children };
  const lead = first.children[0];
  if (lead?.type !== 'text') return { key, task: null, children };
  const match = TASK.exec(lead.text);
  if (!match) return { key, task: null, children };
  const rest: MdInline[] = [
    { type: 'text', text: lead.text.slice(match[0].length) },
    ...first.children.slice(1),
  ];
  return {
    key,
    task: match[1] === ' ' ? 'open' : 'done',
    children: [{ ...first, children: rest }, ...children.slice(1)],
  };
}

/** Inline tokens into inline nodes. Unknown ones, raw HTML included, become their text. */
function inlines(tokens: readonly Token[]): MdInline[] {
  const stack: {
    type: 'strong' | 'em' | 'strike' | 'link';
    href: string | null;
    children: MdInline[];
  }[] = [];
  const root: MdInline[] = [];
  const target = (): MdInline[] => stack.at(-1)?.children ?? root;
  const text = (value: string) => {
    if (value === '') return;
    const into = target();
    const last = into.at(-1);
    if (last?.type === 'text') into[into.length - 1] = { type: 'text', text: last.text + value };
    else into.push({ type: 'text', text: value });
  };
  for (const token of tokens) {
    switch (token.type) {
      case 'text':
      case 'text_special':
      case 'html_inline':
        text(token.content);
        break;
      case 'softbreak':
        text('\n');
        break;
      case 'hardbreak':
        target().push({ type: 'break' });
        break;
      case 'code_inline':
        target().push({ type: 'code', text: token.content });
        break;
      case 'strong_open':
        stack.push({ type: 'strong', href: null, children: [] });
        break;
      case 'em_open':
        stack.push({ type: 'em', href: null, children: [] });
        break;
      case 's_open':
        stack.push({ type: 'strike', href: null, children: [] });
        break;
      case 'link_open':
        stack.push({ type: 'link', href: allowedHref(attr(token, 'href')), children: [] });
        break;
      case 'strong_close':
      case 'em_close':
      case 's_close':
      case 'link_close': {
        const open = stack.pop();
        if (!open) break;
        const node: MdInline =
          open.type === 'link'
            ? { type: 'link', href: open.href, children: open.children }
            : { type: open.type, children: open.children };
        target().push(node);
        break;
      }
      case 'image':
        target().push({
          type: 'image',
          href: allowedHref(attr(token, 'src')),
          alt: token.content,
        });
        break;
      default:
        text(token.content);
        break;
    }
  }
  // Anything left open (it should not be) keeps its content.
  while (stack.length > 0) {
    const open = stack.pop();
    if (open) target().push(...open.children);
  }
  return root;
}
