/**
 * The markdown tree the renderer draws (ADR 0003): our own node types, built from the parser's
 * tokens by `parse.ts` alone, so the components never see the parser.
 */

/** A run of inline content. */
export type MdInline =
  | { readonly type: 'text'; readonly text: string }
  | { readonly type: 'code'; readonly text: string }
  | { readonly type: 'strong' | 'em' | 'strike'; readonly children: readonly MdInline[] }
  /** `href` is set only when it passed the link allowlist; otherwise the link is plain text. */
  | { readonly type: 'link'; readonly href: string | null; readonly children: readonly MdInline[] }
  /** Images are never loaded: drawn as a link to `href` (allowed only) with the alt text. */
  | { readonly type: 'image'; readonly href: string | null; readonly alt: string }
  | { readonly type: 'break' };

/** One list item; `task` is set for a task-list item (`- [ ]` or `- [x]`). */
export interface MdListItem {
  readonly key: string;
  readonly task: 'open' | 'done' | null;
  readonly children: readonly MdBlock[];
}

/** A table cell's alignment. */
export type MdAlign = 'left' | 'center' | 'right' | null;

/** A block. `key` is stable while a message grows: it comes from the block's source lines. */
export type MdBlock =
  | {
      readonly type: 'paragraph';
      readonly key: string;
      /** A tight list item's paragraph, drawn without a paragraph's spacing. */
      readonly tight: boolean;
      readonly children: readonly MdInline[];
    }
  | {
      readonly type: 'heading';
      readonly key: string;
      readonly level: 1 | 2 | 3 | 4 | 5 | 6;
      readonly children: readonly MdInline[];
    }
  | {
      readonly type: 'code';
      readonly key: string;
      /** The fence's language, lower-cased; null for none or an indented block. */
      readonly lang: string | null;
      readonly code: string;
      /** The fence is closed (or the message is complete): it may be highlighted. */
      readonly complete: boolean;
    }
  | {
      readonly type: 'list';
      readonly key: string;
      readonly ordered: boolean;
      readonly start: number | null;
      readonly items: readonly MdListItem[];
    }
  | { readonly type: 'quote'; readonly key: string; readonly children: readonly MdBlock[] }
  | {
      readonly type: 'table';
      readonly key: string;
      readonly align: readonly MdAlign[];
      readonly head: readonly (readonly MdInline[])[];
      readonly rows: readonly (readonly (readonly MdInline[])[])[];
    }
  | { readonly type: 'rule'; readonly key: string }
  /** Anything else, raw HTML included: its text, as text. */
  | { readonly type: 'text'; readonly key: string; readonly text: string };
