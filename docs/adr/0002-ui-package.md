# 2. A UI package: `@nakama/ui`

- **Status:** proposed
- **Issue:** none; the maintainer asked for the split while SHL-8's workbench was reviewed

## Context

Everything the webview shows lives in `apps/desktop/src`. That mixes two kinds of code:

- **Generic pieces:**
  - design tokens and the theme;
  - buttons;
  - status pills and dots, relative times, the tooltip;
  - the masonry layout, cards and empty-state blocks;
  - the sidebar's icons and logo.

  None of them need to know where their data comes from.

- **The app's composition:**
  - screens, routing and the shell;
  - the Tauri bindings and the composables that call them (`useSessions`, `useConnection`, …).

Nothing stops a generic piece from importing a binding or a composable, and nothing marks which code
is which. Every new screen (Agents, Usage, Stats, the menu bar's popover) and the docs site (DOC-D1)
will want the same pieces. SHL-8's Storybook workbench needs them to render without a backend.

ADR 0001 fixes the tooling any answer must work with:

- Vue 3 single-file components;
- tsrs type-checking `.vue` files through `@vue/content-mapper`;
- oxlint with type information;
- one Vite build for the WKWebView.

## Options

1. **Folders in the app, with a lint boundary.** It's the smallest change. But the boundary rests on
   paths inside one package, and the pieces cannot be used anywhere else without moving later.
2. **A workspace package with a build step** (compiled `.js`, `.d.ts` and CSS in `dist/`). It's the
   usual library shape. But tsrs, the Vue content mapper and Vite would see two programs. Every
   change would need a rebuild before the app sees it, `.d.ts` output from `.vue` files needs
   tooling the repo does not have (no `vue-tsc`, ADR 0001), and the app's Vite build would bundle
   already-compiled components.
3. **A workspace package consumed from source.** `packages/ui` exports its `.ts`, `.vue` and `.css`
   files as they are, and the app imports them through the workspace. Vite compiles them with the
   app, and tsrs follows the imports, so there is one program and no build step. The boundary is a
   package boundary, and other consumers can use the package the same way.

## Decision

**Option 3: `packages/ui`, published in the workspace as `@nakama/ui` and consumed from source.**

### Where code goes

- **`packages/ui` holds generic pieces:** anything a screen composes that would make sense on another
  screen, or with other data. That covers:
  - tokens, the theme and base styles, buttons included;
  - status pills and dots, relative time, the tooltip;
  - sidebar parts (icons, logo, connection dot);
  - count cards, empty-state blocks and the masonry layout;
  - their tests, their stories and the test helpers they use.
- **`apps/desktop` keeps the app:** screens, routing, the shell, the Tauri bindings and the
  composables that talk to the backend.
- **Screen-specific compositions stay in the app** until a second screen needs them; a Home project
  card is Home's. When in doubt, start in the app; moving a piece to the package later is cheap.

### Imports

- `@nakama/ui` never imports the app (`@nakama/desktop`, anything under `apps/`, `bindings`) or
  Tauri (`@tauri-apps/*`). A piece gets data through props, slots and events, and declares the types
  it needs. For example, it declares its own session status type, and the app checks that its
  bindings still match it.
- oxlint enforces this with `no-restricted-imports`, scoped to `packages/ui/**` in `.oxlintrc.json`.
  `packages/ui/tests/boundary.test.ts` lints a fixture that breaks every part of the rule.
- The app imports the package by path: `@nakama/ui/<folder>/<file>`, with `.vue` and `.css`
  extensions written out and `.ts` left off, for example:
  - `@nakama/ui/status/StatusPill.vue`
  - `@nakama/ui/styles/theme`

  There are no barrel files, so a component's import says which file it is.

## Consequences

- **One program:** Vite and tsrs see the package's source, so a change in a component shows up in
  the app at once and type errors point at the package's own files. `pnpm check` also type-checks
  the package on its own (`packages/ui/tsconfig.lib.json`), so the package cannot lean on the app's
  types.
- **The package owns:**
  - its own Vitest project (`ui`, in the root `vitest run`);
  - the Vue plugin configuration every Vite config shares (`@nakama/ui/vue-plugin`);
  - the fonts.
- **Storybook and the WebKit story tests** move to `packages/ui`: the workbench is where generic
  pieces are built. The app's screen stories stay beside their screens, and the package's Storybook
  loads them too. That one tooling file (`packages/ui/.storybook/main.ts`) looks into the app; the
  package's source never does.
- **A piece that needs the backend cannot live in the package.** It splits instead: the view goes in
  the package, and the app composes it with the data.
- **Moving later is cheap either way:** a piece can move between the app and the package by changing
  imports only, because both are compiled from source.
