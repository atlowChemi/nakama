# 3. Markdown rendering

- **Status:** accepted (2026-12-03, approved by the maintainer)
- **Issue:** CNV-D1 ([#51](https://github.com/atlowChemi/nakama/issues/51))

## Context

Agents answer in markdown: paragraphs, emphasis, inline code, fenced code blocks, lists, task lists,
tables, links, quotes and bare URLs. The Agents screen renders those messages (PRD 08 FR-5, CNV-3),
and agent panels render markdown blocks of up to 50,000 characters (PRD 12, "sanitized as in PRD
08"). PRD 08 leaves the renderer open between a CommonMark parser in the UI with an allowlist
sanitizer and an AST built in Rust and sent to the UI as structured nodes.

Constraints:

- **Agent output is untrusted.** The webview can call Tauri commands, so injected HTML or script
  could act as the app. PRD 08 FR-5 asks for no raw HTML, no scripts, and links that open in the
  browser. AC-4 asks that `<script>` and `<img onerror>` in a message render **as text**.
- **Long, live conversations.** A transcript can have 50,000 lines and must open in under 2 seconds
  (AC-3); messages appear as they are written (FR-6, FR-7). V2's owned sessions stream text deltas,
  so one message can be re-rendered many times a second.
- **Independent of the event source** (V2): the renderer takes markdown text, not transcript types,
  so Claude Code transcripts, the Agent SDK, OpenCode and Codex all feed the same component.
- **Generic UI lives in `packages/ui`** (ADR 0002): no app or Tauri imports, a story for every
  component, data in through props and out through events.
- **The CSP stays as it is:** `default-src 'self'`, `img-src 'self' data:` and `style-src 'self'`
  (no inline styles in production).
- **No new dependency without the maintainer's approval** (AGENTS.md). This ADR proposes; nothing is
  installed.

PRD 08 does not ask for syntax highlighting; the maintainer chose to add it, and it is decided
below too.

## How the options were measured

Everything was installed in a scratch folder outside the repo, with `npm install --ignore-scripts
--before 2026-11-19` (so only versions at least two weeks old, as `minimumReleaseAge` requires), and
deleted afterwards. Nothing was added to the repo.

- **Bundle size:** esbuild 0.28.2, `--bundle --minify --format=esm --platform=browser`, of an entry
  that imports only what the option uses; gzip `-9` of the result.
- **Parse time:** Playwright's WebKit (Safari 27.2 engine) on an Apple silicon Mac, averaged over
  repeated runs, on generated agent-style markdown with headings, paragraphs, inline code, links,
  bare URLs, code blocks, tables, task lists and quotes: 2 KB, 10 KB and 50 KB.
- **Streaming:** the 10 KB message re-parsed from scratch every 100 characters (100 parses), the
  worst case of a delta stream with no incremental parsing.
- **CommonMark compliance:** the 652 examples of `commonmark-spec` 0.31.2, rendered with each
  parser's own HTML renderer. The comparison collapses whitespace between tags, treats `<hr />` and
  `<hr>` alike, and ignores attributes on `<pre>` and `<code>`, so only structure is compared.
- **Agent-style output:** 20 snippets of the markdown agents write (nested numbered lists, bold
  labels, `snake_case` names, two-space line breaks, task lists, e-mail addresses, quotes, fences
  inside lists), rendered by two parsers and compared the same way.
- **Second round (TanStack, 2026-12-03):** the same method, re-running markdown-it and marked beside
  it. Their parse times matched the first round within noise.
- **Shiki as accepted:** `@shikijs/core`, `@shikijs/engine-javascript` and `@shikijs/langs` with the
  CSS-variables theme and the 12 languages, bundled with code splitting, and a few other languages
  behind dynamic imports.
- **Rust:** a release build (`strip = true`) of a small binary per crate, against the same binary
  without the crate; parse time is the same documents, natively.

## Options

### 1. markdown-it, rendering its tokens into our own Vue components

`markdown-it` parses into a flat token stream. We never call its HTML renderer: a function in
`packages/ui` turns the tokens into a small node tree of our own, and a Vue render function maps
each node to an element or component (paragraph, list, table, `MdCodeBlock`, `MdLink`, …). No HTML
string is built at any point, there is no `v-html`, and so there is nothing to sanitize.

- **Security:** safe at the parser and again at the renderer.
  - `html: false` makes raw HTML plain text: `<script>` and `<img onerror>` come out as their own
    characters (checked).
  - Its `validateLink` drops `javascript:`, `vbscript:`, `file:` and non-image `data:` links, after
    decoding entities (`jav&#x61;script:`), in any case, and through `<…>` autolinks (all checked);
    the text stays as text.
  - It still passes relative (`/x`), protocol-relative (`//host`) and `data:image/…` URLs, so the
    renderer adds its own allowlist (see Decision).
  - Vue escapes every text node and attribute, so a token's content can never become markup.
- **Speed (WebKit):** 0.16 ms for 2 KB, 0.52 ms for 10 KB, 2.3–3.1 ms for 50 KB; 25–32 ms for the
  100 re-parses of the streaming test, about 0.3 ms each.
- **Size:** 99.7 KB minified, **41.0 KB gzipped**. The parser is half of it; the HTML entity
  table is a fifth and linkify-it a tenth.
- **Dependencies:** 7 packages (markdown-it and 6 transitive). `argparse` only serves markdown-it's
  command-line tool and is not in the bundle.
- **CommonMark:** 640 of 652 examples. 10 of the 12 misses are in the Tabs section, where the
  comparison's whitespace handling is the likely cause; the others are one entity and one setext
  heading example.
- **GFM:** tables and strikethrough built in; bare `https://` URLs and e-mail addresses through
  `linkify: true` (linkify-it; a bare `www.` host is not linked by default). Task lists are not
  built in: the renderer reads a leading `[ ]` or `[x]` in a list item, which is a few lines.
- **Maintenance and licence:** MIT; ships its own TypeScript types; 15.0.3 was published
  2026-10-16, and its dependencies through 2026.
- **Vue fit:** good. Tokens carry `map` (source line ranges), which make stable keys, so Vue
  reuses unchanged blocks while a message streams.
- **Testability:** markdown to node tree is a pure function, tested with Vitest without a DOM. The
  component gets WebKit stories with axe, including hostile fixtures.

### 2. marked's lexer, rendering its tokens into our own Vue components

Same architecture as option 1, with `marked`'s `Lexer.lex` producing a token tree.

- **Security:** weaker at the parser. marked has no switch to stop raw HTML: `<script>` lines come
  back as `html` tokens, and link URLs are not checked (`javascript:` arrives as an `href`). The
  renderer must turn `html` tokens into text and filter every URL itself; it would do the second
  anyway, but nothing backs it up.
- **Speed (WebKit):** the same as option 1 (0.14 / 0.58 / 2.6 ms; 25 ms streaming).
- **Size:** 51.5 KB minified, **15.4 KB gzipped**, about a third of markdown-it.
- **Dependencies:** 1 package, no transitive ones.
- **CommonMark:** 609 of 652 examples (93%). Apart from the same 10 Tabs examples, the misses are
  entities (6), paragraphs and list items (4 each), setext headings and links (3 each), block quotes
  and raw HTML (2 each) and single examples elsewhere. (A first, stricter comparison that did not
  treat `<hr />` and `<hr>` alike gave 553; the 609 is the fair figure.)
- **GFM:** tables, strikethrough, task lists and bare-URL autolinks, all built in.
- **Maintenance and licence:** MIT, very active (a release most weeks), but a breaking major about
  every four months (11.0.0 in 2023-11 to 18.0.0 in 2026-04). Measured version 18.2.1.
- **Vue fit and testability:** as option 1.

### 3. HTML string plus a sanitizer, inserted with `v-html`

markdown-it or marked renders HTML, DOMPurify cleans it, and the component sets it with `v-html`.
This is the common web approach and the "parser plus allowlist sanitizer" of PRD 08.

- **Security:** depends on the sanitizer's configuration and on WebKit parsing the HTML the way
  DOMPurify expects; an HTML string from untrusted input exists in the app. DOMPurify **removes**
  `<script>` and `onerror` instead of showing them, which does not meet AC-4's "renders as text"
  with marked (markdown-it with `html: false` escapes them first). With marked, DOMPurify left
  `<img src="x">`; only the CSP stops the request.
- **Speed (WebKit):** 2.8–3.1 ms for 10 KB and 13–15 ms for 50 KB, **5 times slower** than tokens
  alone because of the sanitize pass; 161–174 ms for the streaming test.
- **Size:** markdown-it + DOMPurify 52.6 KB gzipped; marked + DOMPurify 27.2 KB gzipped.
- **Dependencies:** option 1 or 2 plus DOMPurify (2 packages; MPL-2.0 or Apache-2.0).
- **Vue fit:** poor. Our components (code block with copy, link handling, table wrapper) cannot be
  used inside a `v-html` string; Vue replaces the whole subtree on every change, so streaming
  rebuilds the message's DOM each time.

### 4. Parse in Rust and send structured nodes to the UI

A crate in `nakama-core` parses markdown, and the UI receives a typed node tree (through specta) and
renders it with the same kind of Vue components as options 1 and 2. This is the PRD's second option.

- **Crates measured:**

  | Crate                         | New crates in Nakama's lock | Binary growth | Parse 10 KB / 50 KB | Bare-URL autolinks |
  | ----------------------------- | --------------------------- | ------------- | ------------------- | ------------------ |
  | `pulldown-cmark` 0.13.6 (MIT) | 2 (`unicase` too)           | +270 KB       | 0.04 / 0.19 ms      | No                 |
  | `comrak` 1.3.0 (BSD-2-Clause) | 8                           | +517 KB       | 0.15 / 0.69 ms      | Yes                |
  | `markdown` 1.0.0 (MIT, mdast) | 2 (`unicode-id` too)        | +468 KB       | 1.8 / 12 ms (+JSON) | Yes                |

  `bitflags` and `memchr` are already in Nakama's lock.

- **Security:** the strictest: the webview never sees markdown it could misparse, only nodes. Raw
  HTML arrives as an `Html` node that the UI renders as text. URLs still need the same allowlist,
  on either side.
- **Speed:** parsing is more than 10 times faster than in the webview, but each render now crosses
  IPC. The node tree is larger than the text (`markdown`'s mdast JSON with positions was 22 times
  the input: 222 KB for 10 KB), and the webview still parses that JSON. With V2's streaming, every
  delta becomes a command call or event carrying a fresh tree.
- **Fit:** worse for the package and for V2.
  - The component no longer takes markdown: stories, the docs site and any non-Tauri consumer need
    pre-parsed node fixtures or a backend.
  - Every event source must route its text through a Rust command before it can render.
  - `pulldown-cmark`, the lightest, has no bare-URL autolinks, which agents use constantly; adding
    them means our own linkifier in Rust or the heavier `comrak`.
- **When it would win:** if markdown also had to be read outside the webview (for example
  notifications or search). Nothing in the spec needs that now. Panel markdown (PRD 12) is already
  validated in Rust for its length; it can be rendered by the same UI component.

### 5. A hand-written subset renderer

Our own parser for a subset: paragraphs, emphasis, inline code, fences, lists, links, tables.

- **Security:** as good as we write it; no dependency to trust.
- **Size and dependencies:** none, apart from the code.
- **Correctness:** the hard part. CommonMark's emphasis and list rules, lazy continuation lines,
  nested blocks inside list items, and tables with escaped pipes are where hand-written parsers
  break, and agent output uses all of them. Every misrender becomes a bug report; the spec suite
  (652 examples) would be the test plan.
- **Effort:** likely 1,000 or more lines with tests, against one dependency.

### Also considered

- **micromark with `mdast-util-from-markdown` and GFM:** a well-specified mdast tree, but
  **59 packages**, 23.7 KB gzipped, and the slowest measured (4.9 ms for 10 KB, 25 ms for 50 KB,
  271 ms streaming). Its browser build decodes named entities by setting `innerHTML` on a detached
  element; the names are limited to letters and digits, so that is safe, but it is an `innerHTML` in
  the path.
- **markdown-exit 2.1.3:** a TypeScript rewrite of markdown-it, 37.5 KB gzipped with 6 packages.
  Too young to choose over the original.
- **TanStack Markdown 1.2.0:** the smallest and fastest (5.8 KB gzipped with its autolinks and
  streaming extensions, 1 package, 0.3 ms for 10 KB) with a tree that maps directly onto Vue
  components, but deliberately not full CommonMark or GFM: 408 of 652 examples, and on agent output
  no setext headings, two-space line breaks or e-mail links, with adjacent quotes merged; two months
  past 1.0.

## Syntax highlighting

| Option                                    | Gzipped, 12 languages | Packages  | 26 KB of Rust | Output                            |
| ----------------------------------------- | --------------------- | --------- | ------------- | --------------------------------- |
| None                                      | 0                     | 0         | —             | Plain monospace                   |
| Shiki 4.6.0 core, JavaScript regex engine | 134.3 KB              | 42        | 19.5 ms       | Tokens with colours               |
| TanStack Highlight 1.2.12                 | 8.0 KB                | 1         | 0.7 ms        | Flat tokens with 20 class names   |
| `lowlight` 3.3.0 (highlight.js 11.11)     | 23.6 KB               | 6         | 2.7 ms        | A hast tree with `hljs-*` classes |
| `highlight.js` 11.12.0 core               | 22.9 KB               | 1         | 3.6 ms        | An HTML string                    |
| `syntect` 5.3.0 in Rust (`default-fancy`) | —                     | 38 crates | —             | Styled spans; +2.2 MB binary      |

The 12 languages are bash, TypeScript, JavaScript, JSON, Rust, Python, Go, diff, YAML, XML/HTML,
CSS and SQL. Shiki's size is with the CSS-variables theme and no other theme (two GitHub themes
instead made it 136.9 KB). Times are WebKit, highlighting 26 KB of Rust.

- **Shiki** highlights as well as VS Code, from the same TextMate grammars, including embedded code
  such as template literals and `<script>` and `<style>` inside HTML. Its cost is 17 times TanStack
  Highlight's size and 28 times its time. Highlighting only completed code blocks, once each, and
  loading Shiki on first use keep that cost off streaming and off startup.
- **Considered:**
  - **TanStack Highlight 1.2.12:** the smallest and fastest (8.0 KB, 1 package, 0.7 ms, 79
    languages, 20 shared classes), but its grammars are hand-written regular expressions, simpler
    than TextMate grammars, and it is two months past 1.0.
  - **lowlight 3.3.0:** established and themeable by class, but its highlight.js grammars are also
    regex-based, and it is 3 times TanStack Highlight's size for less accuracy than Shiki.
  - **highlight.js alone** returns HTML, which brings back `v-html`; **syntect** would move
    highlighting into Rust and add 2.2 MB to the binary.

## Decision

**Accepted: markdown-it, rendered from its tokens into our own Vue components, and Shiki core with
the JavaScript regular-expression engine and the CSS-variables theme for code blocks.** The
maintainer approved both on 2026-12-03, with the packages listed below.

The main reasons:

- No HTML string is ever built and nothing is inserted with `v-html`, so the UI gets the
  "structured nodes" property PRD 08 credits to the Rust option without the IPC cost. Raw HTML and
  dangerous link schemes are stopped at the parser as well as at the renderer.
- It takes plain markdown, so it lives in `packages/ui`, has stories with markdown fixtures, and
  renders any V2 event source and agent panels with the same component.
- It is fast enough to re-parse a streaming message every frame, and complete messages are parsed
  once and only when the virtual list shows them.
- Among the parsers measured it is the most correct (640 of 652 CommonMark examples), against
  marked's 609 and TanStack Markdown's 408. Agent output is not controlled content, so the parser
  must cope with whatever markdown the agent writes.
- Shiki gives the best highlighting quality. Its size and time are acceptable in a local app that
  reads its bundle from disk and highlights each completed block once.

### Rules for the renderer (CNV-3)

- **Component:** `@nakama/ui/markdown/Markdown.vue` takes `source: string` and emits
  `open-link` with the URL. The app handles the event; the package never imports Tauri.
- **Parser options:** `new MarkdownIt({ html: false, linkify: true, typographer: false })`, created
  once. markdown-it is imported only by one adapter file that returns our own node types.
- **No raw markup:** no `v-html`, `innerHTML` or `insertAdjacentHTML` in the markdown or
  highlighting code; a unit test checks the files. Unknown token types render their text content.
- **Links:** an `href` is rendered only if `new URL(href)` parses on its own (absolute) with
  protocol `http:`, `https:` or `mailto:`. Anything else, including relative and
  protocol-relative URLs, renders as plain text. A click calls `preventDefault()` and emits
  `open-link`, and the app opens the URL with `NSWorkspace` through a command. The app already
  calls `NSWorkspace` through `objc2`, so no opener plugin is needed. The command checks the scheme
  again.
- **Navigation guard:** each window gets an `on_navigation` handler that refuses any URL outside
  the app's own origin, so a link that somehow escapes the click handler cannot replace the app.
- **Images are not loaded:** an image renders as a link to its URL with its alt text (or as text if
  the URL fails the allowlist). Remote images would be tracking pixels, and the CSP blocks them
  anyway.
- **Hostile fixtures** in tests and stories:
  - `<script>`, `<img onerror>` and `<a href="javascript:…">`;
  - `[x](javascript:…)`, entity-encoded and mixed-case schemes, `<javascript:…>`;
  - `data:`, `file:`, relative and protocol-relative links;
  - a remote image.

  The rendered DOM must contain no `script`, `img`, `iframe`, `on*` attribute or disallowed `href`.

- **Streaming:** complete messages are parsed once and cached by item. A message that is still
  growing is re-parsed at most once per animation frame; block keys come from the tokens' source
  line ranges. While it grows, a last line that holds only block markers (`#`, `-`, `*`, `>`, a
  list number, or a run of `=` or `-`) is left out until more text arrives, so empty headings and
  list items, and a `-` briefly turning the line above into a heading, never flash.

### Rules for highlighting (CNV-3)

- **Setup:** `createHighlighterCoreSync` from `@shikijs/core` with `createJavaScriptRegexEngine()`
  from `@shikijs/engine-javascript` (no WebAssembly), the theme from
  `createCssVariablesTheme({ name: 'nakama' })` (in `@shikijs/core`; `@shikijs/themes` is not
  added), and the 12 languages above imported one by one from `@shikijs/langs/<name>`. Never the
  `shiki` package or its bundled entry points, which pull in every language and theme.
- **Loaded on first use:** the highlighter module is imported dynamically the first time a completed
  code block renders; until it arrives the block shows plain monospace text. Startup never pays for
  Shiki.
- **Other languages:** a fixed map from language name to `() => import('@shikijs/langs/<name>')`,
  registered with `loadLanguageSync` when it resolves. Vite splits each into its own chunk; measured
  chunks were 0.6 to 14.6 KB gzipped (Dockerfile, TOML, Kotlin, Java, Swift). An unknown or
  unlisted language stays plain text, with its name as the block's label.
- **Only completed blocks:** a fence is highlighted once it is closed or its message is complete.
  While a block streams it shows plain monospace text, so Shiki never runs per frame.
- **Cache:** results are cached by language and code text in a bounded map (least recently used
  first out), so scrolling back, re-mounting under virtualization and the same snippet in two
  messages never highlight twice.
- **Rendering:** `codeToTokens(code, { lang, theme: 'nakama' })` returns lines of tokens whose
  `color` is a CSS variable (`var(--shiki-token-keyword)`). `MdCodeBlock` renders one `<span>` per
  token with that colour bound through `:style` (CSSOM, allowed by `style-src 'self'`); no HTML from
  Shiki is used.
- **Theme:** the design tokens define Shiki's variables for light and dark mode:
  `--shiki-foreground`, `--shiki-background`, and `--shiki-token-` followed by `keyword`,
  `string`, `string-expression`, `comment`, `constant`, `function`, `parameter`, `punctuation`,
  `link`, `inserted`, `deleted` and `changed`; plus the 16 `--shiki-ansi-*` colours if ANSI output
  is ever highlighted. Switching the theme only changes CSS variables; nothing is highlighted again.

### Code themes

Shiki's bundled themes are a reason for choosing it: they let users pick a code theme later.

- **Default:** the CSS-variables theme above, mapped to our design tokens, so code follows the
  app's light and dark mode with no theme files at all.
- **Later: a code-theme picker** in Settings › Appearance offering Shiki's bundled themes (65 in
  `@shikijs/themes` 4.6.0) as a light and a dark choice, preset to a theme family's pair where it
  has one (GitHub Light and Dark, Catppuccin Latte and Mocha, Solarized, Gruvbox, …).
  - **Loaded on demand:** only the chosen themes, each from its own module
    (`() => import('@shikijs/themes/<name>')`, registered with `loadThemeSync`); a theme is 2.6 to
    8.6 KB gzipped (GitHub Light, GitHub Dark, One Dark Pro and Catppuccin Mocha measured).
  - **Same rendering rules:** `codeToTokens(code, { lang, themes: { light, dark } })`, with each
    token's colours bound through `:style` (Shiki's light colour plus a `--shiki-dark` variable the
    dark-mode CSS selects), never `v-html`. The cache key adds the theme pair, so changing it
    highlights visible blocks again once.
  - **The package:** `@shikijs/themes` 4.6.0 (MIT; its only dependency, `@shikijs/types`, is already
    in the approved list) was part of the 43 Shiki packages the maintainer approved. It is added
    with the picker, not by CNV-3.
- **No cost now:** themes are separate imports, so nothing of them ships until the picker exists.

### Dependencies approved (2026-12-03)

CNV-3 adds exactly these, in `packages/ui` (`@nakama/ui`) `dependencies`; the lockfile must then
contain exactly the transitive packages below. All were published more than two weeks before
2026-12-03, as `minimumReleaseAge` requires.

**Direct:**

| Package                      | Version | Licence | Why                               |
| ---------------------------- | ------- | ------- | --------------------------------- |
| `markdown-it`                | 15.0.3  | MIT     | The parser                        |
| `@shikijs/core`              | 4.6.0   | MIT     | The highlighter and CSS variables |
| `@shikijs/engine-javascript` | 4.6.0   | MIT     | Regular expressions without WASM  |
| `@shikijs/langs`             | 4.6.0   | MIT     | The grammars, imported one by one |

**Transitive, markdown-it (6):** `entities` 8.1.0 (BSD-2-Clause), `linkify-it` 6.1.0, `mdurl`
2.1.0, `punycode.js` 2.3.1, `uc.micro` 3.0.0 (MIT), and `argparse` 3.0.4 (PSF-2.0; only
markdown-it's command-line tool, not bundled).

**Transitive, Shiki (39, all MIT unless noted):** `@shikijs/primitive` 4.6.0, `@shikijs/types`
4.6.0, `@shikijs/vscode-textmate` 10.1.0, `@types/hast` 3.0.5, `@types/mdast` 4.0.4,
`@types/unist` 3.0.3, `@ungap/structured-clone` 1.4.0 (ISC), `ccount` 2.0.1,
`character-entities-html4` 2.1.0, `character-entities-legacy` 3.0.0, `comma-separated-tokens` 2.0.3,
`dequal` 2.0.3 (already in the lockfile), `devlop` 1.1.0, `hast-util-to-html` 9.0.7,
`hast-util-whitespace` 3.0.0, `html-void-elements` 3.0.0, `mdast-util-to-hast` 13.2.2,
`micromark-util-character` 2.1.1, `micromark-util-encode` 2.0.1, `micromark-util-sanitize-uri`
2.0.1, `micromark-util-symbol` 2.0.1, `micromark-util-types` 2.0.3, `oniguruma-parser` 0.12.2,
`oniguruma-to-es` 4.3.6, `property-information` 7.2.0, `regex` 6.1.0, `regex-recursion` 6.0.2,
`regex-utilities` 2.3.0, `space-separated-tokens` 2.0.2, `stringify-entities` 4.0.4, `trim-lines`
3.0.1, `unist-util-is` 6.0.1, `unist-util-position` 5.0.0, `unist-util-stringify-position` 4.0.0,
`unist-util-visit` 5.2.0, `unist-util-visit-parents` 6.1.0, `vfile` 6.0.3, `vfile-message` 4.0.4
and `zwitch` 2.0.4.

That is 49 packages in all (markdown-it's 7 and Shiki's 42). The maintainer's approval of 43 for
Shiki also covers `@shikijs/themes` 4.6.0, which the CSS-variables theme does not need; it comes
with the code-theme picker. No Cargo crate
is added. Later upgrades follow AGENTS.md.

## Consequences

- **One renderer for all markdown.** Conversations, agent panels (PRD 12) and later event sources
  use the same component and the same safety rules.
- **About 41 KB gzipped (100 KB minified) more JavaScript at startup** for markdown-it, and
  134 KB gzipped (825 KB minified) for Shiki and its 12 languages, loaded on the first completed
  code block. The bundle is read from disk, not the network, so this costs parse time, not download.
- **We own the token-to-component mapping,** including task lists, link handling and code tokens.
  It is more code than `v-html`, but it is where the safety rules live, and it lets code blocks,
  tables and links be real components with stories.
- **Parser-specific code stays in one adapter file,** so moving to marked or TanStack Markdown, or
  to nodes built in Rust, later changes that file and its tests, not the components.
- **Code blocks highlight only when complete,** so a streaming block is plain text until its fence
  closes, and then switches to colour once.
- **The CSP does not change,** and no inline style attributes or `unsafe-inline` are needed: token
  colours are set through CSSOM and resolve to our CSS variables.
