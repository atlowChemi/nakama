# 3. Markdown rendering

- **Status:** proposed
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

PRD 08 does not ask for syntax highlighting. It is covered below as a separate, optional choice.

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

### 6. TanStack Markdown, rendering its tree into our own Vue components

`@tanstack/markdown` parses into a plain, serializable document tree (`parseMarkdown` from
`@tanstack/markdown/parser`); its HTML, React and Octane renderers are separate entry points we
would not import. Measured version 1.2.0, with its opt-in `autolinks` and `streaming` extensions.

- **Security:** safe by default at the parser, with a hook for our own policy.
  - Raw HTML is text unless `allowHtml` is set: `<script>` and `<img onerror>` come back as text
    nodes (checked).
  - Its default URL filter drops any scheme except `http`, `https`, `mailto` and `tel`
    (`javascript:` in any case, `file:`, `data:`); the link becomes its text, and a `data:` image
    keeps an empty `src` (all checked).
  - It does not decode entities in URLs, so `jav&#x61;script:alert(1)` survives as a literal `href`
    (harmless as a literal, but it shows the filter is a pattern on the raw text). Relative and
    protocol-relative URLs pass too.
  - `urlTransform(url, kind, defaultUrl)` sees every link and image URL before the tree is built and
    can return `null`, so our allowlist can run inside the parser instead of after it.
- **Speed (WebKit):** the fastest parser measured: 0.07 ms for 2 KB, 0.17 ms for 10 KB, 0.95–1.0 ms
  for 50 KB; 12–13 ms for the streaming test. With both extensions: 0.29 ms and 1.2–1.3 ms, 15–16 ms
  streaming. That is 2 to 3 times faster than markdown-it, which is already far inside a frame.
- **Size:** parser alone 12.7 KB minified, **5.2 KB gzipped**; with both extensions 14.2 KB,
  **5.8 KB gzipped**. The smallest option by far.
- **Dependencies:** 1 package, no runtime dependencies (`react` and `octane` are optional peers,
  not installed).
- **CommonMark:** **408 of 652 examples (63%)**, and 406 with the autolinks extension. The package
  says so itself: it "is intentionally not a complete CommonMark, GFM, MDX, or general
  content-processing implementation", aimed at controlled blog and docs content. The misses are
  broad: emphasis (52), list items and lists (26), links (22), setext headings (17), autolinks (15),
  HTML blocks and raw HTML (26, moot with HTML off), link reference definitions (14), block quotes
  (10), indented code (9) and others.
- **Agent-style output:** 17 of the 20 snippets matched markdown-it. It has no setext headings
  (`Title` over `===`), no two-space hard line breaks, and no e-mail autolinks; it also merged two
  quotes separated by a blank line into one. On the generated 10 KB fixture, that quote merge was
  the only structural difference.
- **GFM:** tables, task lists (`checked` on the list item) and strikethrough built in. Autolinks are
  not in the core: even CommonMark's `<https://…>` stays text. The `autolinks` extension links
  `http(s)://` URLs, bare or in angle brackets, with trailing punctuation trimmed; it does not link
  e-mail addresses or `www.` hosts.
- **Streaming:** the `streaming` extension does not parse incrementally. It drops trailing blocks
  that are still empty (`## ` with no text yet, a `- ` list item with nothing after it) so they do
  not flash while text arrives; everything else is a full re-parse, as with the other parsers. The
  separate streaming HTML renderer only appends to a message that is a single open code fence, and
  returns HTML, so it does not apply. markdown-it shows the problem the extension solves: on
  `- one\n- two\n  - ` it briefly renders "two" as a heading. The renderer rules below handle that
  for any parser.
- **Maintenance and maturity:** MIT, from TanStack. The repository was created in 2026-07; 0.0.1 was
  published 2026-06-21, 1.0.0 on 2026-10-01, and 1.2.1 on 2026-11-19 (22 releases, 6
  contributors). It is two months past 1.0. 1.2.1 was not yet two weeks old when measured, so 1.2.0
  (2026-11-02) is the version above.
- **Vue fit:** the best of the options. The tree is already the shape our renderer needs (`heading`,
  `paragraph`, `code` with `lang`, `list` with `items`, `table` with `align`, `header` and `rows`,
  `link`, `image`, `strike`, `listItem.checked`), with no React or Octane code involved; the adapter
  would be almost a pass-through. Nodes carry no source positions, so keys come from block order,
  which is enough for appending text.
- **Testability:** as option 1.

### Also considered

- **micromark with `mdast-util-from-markdown` and GFM:** a well-specified mdast tree, but
  **59 packages**, 23.7 KB gzipped, and the slowest measured (4.9 ms for 10 KB, 25 ms for 50 KB,
  271 ms streaming). Its browser build decodes named entities by setting `innerHTML` on a detached
  element; the names are limited to letters and digits, so that is safe, but it is an `innerHTML` in
  the path.
- **markdown-exit 2.1.3:** a TypeScript rewrite of markdown-it, 37.5 KB gzipped with 6 packages.
  Too young to choose over the original.

## Syntax highlighting (optional, separate approval)

PRD 08 does not require it. Code blocks render in the monospace font with the fence's language as a
label either way. If highlighting is wanted:

| Option                                    | Gzipped, 12 languages | Packages  | 26 KB of Rust | Output                            |
| ----------------------------------------- | --------------------- | --------- | ------------- | --------------------------------- |
| None                                      | 0                     | 0         | —             | Plain monospace                   |
| TanStack Highlight 1.2.12                 | 8.0 KB                | 1         | 0.7 ms        | Flat tokens with 20 class names   |
| `lowlight` 3.3.0 (highlight.js 11.11)     | 23.6 KB               | 6         | 2.7 ms        | A hast tree with `hljs-*` classes |
| `highlight.js` 11.12.0 core               | 22.9 KB               | 1         | 3.6 ms        | An HTML string                    |
| Shiki 4.6.0 core, JavaScript regex engine | 136.9 KB              | 43        | 19.5 ms       | Tokens with colours               |
| `syntect` 5.3.0 in Rust (`default-fancy`) | —                     | 38 crates | —             | Styled spans; +2.2 MB binary      |

The 12 languages are bash, TypeScript, JavaScript, JSON, Rust, Python, Go, diff, YAML, XML/HTML,
CSS and SQL. `lowlight`'s `common` set (37 languages) is 52.5 KB gzipped; all 79 of TanStack
Highlight's languages are 27.6 KB gzipped. Times are WebKit, highlighting 26 KB of Rust.

- **TanStack Highlight** fits best if highlighting is wanted.
  - `createHighlighter({ languages })` from `@tanstack/highlight/core`, with only the languages
    imported, and `tokenize(code, { lang })` returns a flat list of `{ className?, value }`
    tokens: no HTML string, and one `<span>` per classed token in Vue.
  - Every language maps to the same 20 classes (`keyword`, `string`, `comment`, `type`, `function`,
    `number`, `variable`, `inserted`, `deleted`, …), so one small set of CSS variables in our design
    tokens themes every language in light and dark mode, with no inline styles under the CSP. Its
    own themes are optional imports we would not use.
  - 79 languages, with aliases (`bash`, `sh`, `zsh` for `shell`; `xml` for `html`). Grammars are
    hand-written regular-expression tokenizers: a spot check handled a TypeScript regex literal with
    a quote, a template literal with nested `${…}`, generics and a shell command line correctly, but
    they are simpler than TextMate grammars.
  - MIT, no dependencies. Young: 1.0.0 on 2026-09-30, 27 releases (the 1.2.x patches came in bursts,
    eleven of them in three days), 8 contributors.
- **lowlight** is the established alternative: its tree also renders into Vue nodes, and its
  `hljs-*` classes can be themed with our tokens too. It is 3 times the size and 4 times slower,
  with 6 packages, and its release is from 2024-12.
- **highlight.js alone** returns HTML, which brings back `v-html`.
- **Shiki** highlights as well as VS Code (TextMate grammars), but costs 17 times TanStack
  Highlight's size, 28 times its time and 43 packages. Its colours are inline styles, so they would
  have to be bound through Vue's `:style` (allowed by the CSP) or mapped to tokens with its
  CSS-variables theme.

## Decision

**Proposed: option 1, markdown-it rendered from its tokens into our own Vue components, with no
highlighting for now.** Awaiting the maintainer's approval.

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

**Why not TanStack Markdown (option 6) now.** It is the smallest, fastest and cleanest fit: one
package, 5.8 KB gzipped, a tree our components can render almost directly, and safe defaults with a
URL hook. But it is deliberately not complete CommonMark or GFM, and the gaps show on agent output:
no setext headings, no two-space line breaks, no e-mail links, no `<https://…>` links without the
extension, merged quotes, and broad emphasis and list differences in the spec. It is also two
months past 1.0. It is the option to revisit: if those gaps close, swapping it in changes only the
adapter.

If the maintainer weighs dependency count and size over correctness and parse-level safety,
**option 2 (marked) is the runner-up**: one package with no dependencies and 15.4 KB gzipped, with
the same renderer and 609 of 652 examples. Moving between any of the three later touches only the
token adapter.

### Rules for the renderer (CNV-3)

- **Component:** `@nakama/ui/markdown/Markdown.vue` takes `source: string` and emits
  `open-link` with the URL. The app handles the event; the package never imports Tauri.
- **Parser options:** `new MarkdownIt({ html: false, linkify: true, typographer: false })`, created
  once. markdown-it is imported only by one adapter file that returns our own node types.
- **No raw markup:** no `v-html`, `innerHTML` or `insertAdjacentHTML` in the markdown code; a unit
  test checks the files. Unknown token types render their text content.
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

### Dependencies this would add (each needs the maintainer's approval)

Added to `packages/ui` (`@nakama/ui`) `dependencies`:

| Package       | Version | Licence      | Why                                        |
| ------------- | ------- | ------------ | ------------------------------------------ |
| `markdown-it` | 15.0.3  | MIT          | The parser                                 |
| `entities`    | 8.1.0   | BSD-2-Clause | Transitive: HTML entity decoding           |
| `linkify-it`  | 6.1.0   | MIT          | Transitive: bare URLs and e-mail addresses |
| `mdurl`       | 2.1.0   | MIT          | Transitive: URL encoding and decoding      |
| `punycode.js` | 2.3.1   | MIT          | Transitive: internationalised domain names |
| `uc.micro`    | 3.0.0   | MIT          | Transitive: Unicode character classes      |
| `argparse`    | 3.0.4   | PSF-2.0      | Transitive: markdown-it's CLI; not bundled |

No Cargo crate is added. All versions were more than two weeks old on 2026-12-03.

If highlighting is approved later, as its own change: `@tanstack/highlight` 1.2.12 (MIT, no
dependencies), importing only the languages we choose. The fallback is `lowlight` 3.3.0 (MIT) with
`highlight.js` 11.11.2 (BSD-3-Clause), `devlop` 1.1.0, `dequal` 2.0.3, `@types/hast` 3.0.5 and
`@types/unist` 3.0.3 (all MIT).

## Consequences

- **One renderer for all markdown.** Conversations, agent panels (PRD 12) and later event sources
  use the same component and the same safety rules.
- **About 41 KB gzipped (100 KB minified) more JavaScript.** The bundle is read from disk, not the
  network, so this mostly costs parse time at startup.
- **We own the token-to-component mapping,** including task lists and link handling. It is more code
  than `v-html`, but it is where the safety rules live, and it lets code blocks, tables and links be
  real components with stories.
- **Parser-specific code stays in one adapter file,** so moving to marked or TanStack Markdown, or
  to nodes built in Rust, later changes that file and its tests, not the components.
- **Highlighting stays open.** Adding TanStack Highlight later changes only `MdCodeBlock` and adds
  its 20 token colours to the design tokens.
- **The CSP does not change,** and no inline styles or `unsafe-inline` are needed.
