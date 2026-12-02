# PRD 01: Foundation

## Goal

A fresh clone on a Mac becomes a working development environment with `pnpm install`, runs an empty
Nakama window with `pnpm tauri dev`, and has CI that enforces linting, formatting, tests and
generated-code freshness from the first pull request. The UI framework is chosen here, from the
options below, with the maintainer's sign-off.

## User stories

- As a contributor, I run one install command and get JavaScript packages, crates and the pinned Rust
  toolchain, so I don't follow a separate rustup and Cargo setup.
- As a contributor, I run the app, the linters and the tests through pnpm scripts that behave the
  same locally and in CI.
- As the maintainer, I see the UI framework options with tradeoffs and pick one in a recorded
  decision.
- As a designer of later screens, I use design tokens that match the design canvas in dark and
  light.

## Functional requirements

- **FR-1 Workspace.** A pnpm workspace with Cargo support enabled (`cargo.enabled`), a
  `rust-toolchain.toml` pinning the Rust version, and `@tauri-apps/cli` as a dev dependency. The Cargo
  workspace is valid on its own (`cargo build` works without pnpm).
- **FR-2 Layout.** Proposed layout (adjust in the first task if the build probe requires it):

  ```
  apps/desktop/            Tauri 2 app: src/ (UI), src-tauri/ (Rust app crate)
  crates/nakama-schema/    Types that cross a process boundary (PRD 02)
  crates/nakama-core/      Reducer, storage, ingest, liveness (PRD 03)
  crates/nakama-helper/    The `nakama` binary: hook, mcp, push, statusline (PRDs 04, 09, 10, 12)
  packages/opencode-plugin/  TypeScript OpenCode plugin (PRD 11)
  packages/schema-ts/      Generated TypeScript types (PRD 02)
  site/                    Docs site (PRD 18)
  ```

- **FR-3 Scripts.** Root scripts: `dev`, `build`, `lint` (oxlint with type-aware rules and the
  TypeScript type check of `.ts` files on tsrs, clippy with `-D warnings`), `lint:fix`, `format`
  (oxfmt `--check`, `cargo fmt --check`), `format:fix`, `test` (Vitest, `cargo test --workspace`),
  `codegen` (PRD 02), `check` (tsrs over the whole app, `.vue` files through Vue's content mapper
  and `.ts` files).
- **FR-4 Conventions.** oxlint and oxfmt configured with denied warnings; rustfmt and clippy
  configured at the workspace root; plain CSS only (no Tailwind, no CSS-in-JS).
- **FR-5 CI.** GitHub Actions on macOS runners for every pull request: install, lint, format check,
  type check, tests, codegen drift check (once PRD 02 lands), and a debug `tauri build`. Rust and pnpm
  caches keyed on lockfiles.
- **FR-6 App skeleton.** A Tauri 2 app that opens one window titled Nakama, with tauri-specta wired
  for typed commands and events (one sample command proves the bindings), and a frontend test runner.
- **FR-7 Design tokens.** Plain CSS custom properties for both themes, taken from the design canvas:
  surfaces (`bg`, `side`, `surface`, `surface2`, `border`, `track`, `codeBg`), text (`text`, `muted`,
  `subtle`), status (`amber`, `amberBg`, `amberBorder`, `blue`, `blueBg`, `idleBg`) and buttons
  (`primaryBg`, `primaryText`, `btnBg`). Light and dark switch with `prefers-color-scheme` and a
  manual override attribute.
- **FR-8 Fonts.** Inter (interface) and JetBrains Mono (paths, commands, ids, times, numbers) are
  bundled with the app, never loaded from the network at runtime. Their licenses (SIL OFL) are
  included.
- **FR-9 UI framework.** Vue 3 with TypeScript, single-file components and scoped plain CSS
  ([ADR 0001](../adr/0001-ui-framework.md)). It consumes the generated TypeScript types and typed
  Tauri commands; `.vue` files are type-checked by tsrs through `@vue/content-mapper` (FND-6) and
  covered by oxlint and oxfmt (FND-1 verifies the coverage).
- **FR-10 Platform.** macOS 26 or later, Apple Silicon only (spec question Q20). The Tauri config,
  CI runners (`macos-26`) and CSS baseline (Safari 26-level WebKit, with CSS anchor positioning)
  follow from this.

### UI framework options (decided: Vue 3)

The spec left this open. The options considered; the maintainer chose Vue 3
([ADR 0001](../adr/0001-ui-framework.md)):

| Option               | For                                                                                                           | Against                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| React 19             | Largest ecosystem (virtual lists, markdown, accessible primitives); most contributors and agents know it well | Largest runtime of the options; re-render discipline needed for a live, high-frequency feed |
| SolidJS              | Fine-grained reactivity suits many small live updates (timers, status pills); small runtime; JSX              | Smaller ecosystem; fewer ready-made accessible components                                   |
| Svelte 5             | Runes give fine-grained updates; very little runtime; scoped plain CSS is native to the component format      | Its own file format and tooling; oxlint support for `.svelte` files is limited today        |
| Preact               | React's model in a few KB; most React libraries work through `preact/compat`                                  | Compatibility edges with newer React-only libraries                                         |
| Vue 3                | Mature, reactive, scoped plain CSS in single-file components                                                  | Own file format and tooling; same oxlint limitation as Svelte                               |
| Lit (web components) | Standards-based, tiny, no build-time framework lock-in                                                        | Least help with app-scale state and routing; smaller set of ready components                |

What matters most here: live updates many times a second without jank (Home, Agents), long
virtualized lists (conversations), accessible keyboard-first controls, and that oxlint and oxfmt
cover the component files.

## Acceptance criteria

- **AC-1** On a Mac with only Xcode Command Line Tools, Node and pnpm installed, `pnpm install`
  installs the pinned Rust toolchain and builds nothing by hand; `pnpm tauri dev` opens the Nakama
  window.
- **AC-2** `cargo build --workspace` and `cargo test --workspace` succeed without pnpm.
- **AC-3** A pull request with a clippy warning, an oxlint warning, or an unformatted file fails CI.
- **AC-4** CI runs on macOS and completes a debug `tauri build`.
- **AC-5** The sample typed command is called from the UI through generated bindings, and a
  frontend unit test and a Rust unit test run in `pnpm test`.
- **AC-6** Every text and background token pair used for text meets 4.5:1 contrast in both themes,
  checked by a test.
- **AC-7** The running app makes no network request for fonts or scripts.
- **AC-8** The UI framework ADR is merged with the maintainer's approval.

## Out of scope

- Application features, the schema and the socket server (PRDs 02 and 03).
- Signing, notarization and release builds (PRD 17).
- The docs site build (PRD 18), beyond reserving `site/` in the workspace.

## Dependencies

None. Everything else depends on this PRD.

## Untested assumptions it depends on

- **Build:** pnpm `cargo.enabled` with a Tauri 2 workspace, including the Rust toolchain install. If
  it fails, the fallback is plain Cargo plus a documented `rustup` step; `Cargo.lock` stays valid
  either way.

## Design references

Token values and type scale: any screen of the design canvas (all five share the same palette).
