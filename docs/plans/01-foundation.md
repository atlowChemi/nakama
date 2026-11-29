# Plan 01: Foundation

PRD: [01 Foundation](../prd/01-foundation.md)\
Milestone: [01 Foundation](https://github.com/atlowChemi/nakama/milestone/1)

### FND-P1 · Probe: pnpm Cargo support with a Tauri 2 workspace

- **Issue:** [#1](https://github.com/atlowChemi/nakama/issues/1)
- **Kind:** probe
- **Stage:** M1
- **Blocked by:** none
- **Build:** On a clean macOS user account, create a throwaway pnpm workspace with `cargo.enabled`, a
  `rust-toolchain.toml`, a two-crate Cargo workspace and a Tauri 2 app. Check that `pnpm install`
  installs the toolchain and crates, `pnpm tauri dev` runs, and `cargo build` works without pnpm.
  If it fails, document the fallback (plain Cargo plus a `rustup` step).
- **Touches:** `docs/probes/FND-P1-pnpm-cargo.md`
- **Tests:** The write-up records versions, commands, output and timings.
- **Done when:** The write-up states keep or fall back, and FND-1 can start from it.
- **Outcome:** Keep pnpm as the entry point ([write-up](../probes/FND-P1-pnpm-cargo.md)).

### FND-D1 · Decision: UI framework

- **Issue:** [#2](https://github.com/atlowChemi/nakama/issues/2)
- **Kind:** decision
- **Stage:** M1
- **Blocked by:** none
- **Build:** An ADR comparing the options in PRD 01 against live-update performance, virtualized
  lists, accessibility, oxlint and oxfmt coverage, and typed Tauri bindings. Optionally a one-day spike
  that builds Home's "Needs you" card in the two front-runners.
- **Touches:** `docs/adr/0001-ui-framework.md`
- **Tests:** None (decision record).
- **Done when:** The maintainer has approved the ADR and it is merged.
- **Outcome:** Vue 3 with TypeScript ([ADR 0001](../adr/0001-ui-framework.md)).

### FND-1 · Workspace and tooling baseline

- **Issue:** [#3](https://github.com/atlowChemi/nakama/issues/3)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-P1
- **Build:** Root `package.json` with the scripts from PRD 01 (FR-3), `pnpm-workspace.yaml`,
  `rust-toolchain.toml`, the Cargo workspace with empty `nakama-schema`, `nakama-core` and
  `nakama-helper` crates, oxlint and oxfmt configs (warnings denied), `rustfmt.toml`, clippy lints.
  Verify how much of a Vue single-file component oxlint and oxfmt cover, and record any gap in
  ADR 0001. Follow the FND-P1 consequences: Rust pinned exactly with the default profile, Tauri's
  crate and npm packages pinned to the same minor version, `.pnpm/` ignored, pnpm's managed
  `.cargo/config.toml` block committed.
- **Touches:** repo root, `crates/*`
- **Tests:** `pnpm lint`, `pnpm format`, `pnpm test` pass on the empty workspace; a deliberately
  unformatted file makes `pnpm format` fail (checked once, by hand, in the PR).
- **Done when:** A fresh clone runs `pnpm install` then all scripts successfully.

### FND-2 · CI on macOS

- **Issue:** [#4](https://github.com/atlowChemi/nakama/issues/4)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-1
- **Build:** GitHub Actions workflow for pull requests and `main`: install, lint, format check, type
  check, tests, with pnpm and Cargo caches. A job slot for the codegen drift check (filled by SCH-3).
- **Touches:** `.github/workflows/ci.yml`
- **Tests:** A PR with a clippy warning fails; the same PR fixed passes.
- **Done when:** CI is required on `main` and green.

### FND-3 · Tauri 2 app skeleton

- **Issue:** [#5](https://github.com/atlowChemi/nakama/issues/5)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-1, FND-D1
- **Build:** `apps/desktop` with Vue 3 and TypeScript (ADR 0001), `vue-tsc` in the `check` script,
  macOS 15 as the minimum and Apple Silicon as the only target, components written only with
  `<script setup>` and the Composition API (so they can move to Vapor Mode later), one window titled
  Nakama, tauri-specta wired
  with one sample typed command called from the UI, and the frontend test runner. CI adds a debug
  `tauri build`.
- **Touches:** `apps/desktop/**`, `.github/workflows/ci.yml`
- **Tests:** A Rust unit test for the command; a frontend test that renders the window's root; the
  debug build in CI.
- **Done when:** `pnpm tauri dev` opens the window and the sample command round-trips.

### FND-4 · Design tokens, base styles and fonts

- **Issue:** [#6](https://github.com/atlowChemi/nakama/issues/6)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-3
- **Build:** Plain CSS custom properties for both themes from the design canvas (PRD 01, FR-7), the
  System, Light and Dark switch mechanism, base element styles, and bundled Inter and JetBrains Mono
  with their OFL licenses.
- **Touches:** `apps/desktop/src/styles/**`, `apps/desktop/public/licenses/**` (the fonts' OFL
  notices; the fonts themselves come from npm)
- **Tests:** A contrast test over every text and background token pair (at least 4.5:1, both themes);
  a test that the built app references no remote font or script URL.
- **Done when:** Tokens are used by the skeleton window and both tests pass in CI.

### FND-5 · Type-aware linting and type checking with tsrs

- **Issue:** [#153](https://github.com/atlowChemi/nakama/issues/153)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** SCH-3
- **Build:** Replace `tsc --noEmit` with Oxlint's type-aware mode on the tsrs backend (the Oxc
  project's Rust port of the TypeScript 7.1 checker): add `tsrs` as a pinned dev dependency, turn on
  `typeAware` and `typeCheck` in `.oxlintrc.json`, and enable the type-aware rules (at least the
  promise rules, such as `no-floating-promises` and `no-misused-promises`, plus the rest of the
  recommended set). Move every tsconfig to TypeScript 7 rules. Drop `tsc --noEmit` from `check`, with
  no side-by-side period: this is a local project, so tsrs replaces it outright. `vue-tsc` stays only
  for `.vue` templates, which Oxlint does not read, until Vue's TypeScript 7 support is stable
  (ADR 0001). Use tsrs as Vitest's typecheck checker if its output matches `tsc`'s; otherwise keep
  Vitest's default and say why.
- **Touches:** `.oxlintrc.json`, `package.json`, `pnpm-workspace.yaml`, `**/tsconfig*.json`,
  `docs/adr/0001-ui-framework.md`, `CONTRIBUTING.md`
- **Tests:** A deliberate type error in a `.ts` file fails `pnpm lint`; a deliberate floating promise
  fails `pnpm lint`; both are checked once and reverted, and recorded in the PR.
- **Done when:** `pnpm verify` and CI pass with no `tsc --noEmit` step, and type errors in `.ts`
  files are reported by `pnpm lint`.

### FND-6 · Vue type checking on tsrs through content mappers

- **Issue:** [#160](https://github.com/atlowChemi/nakama/issues/160)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-5
- **Build:** Type-check `.vue` files with tsrs through TypeScript 7.1 content mappers, using Vue's
  official `@vue/content-mapper` (exact-pinned), and drop `vue-tsc`, `apps/desktop/src/vue-shim.d.ts`,
  `apps/desktop/tsconfig.check.json` and the TypeScript compiler (`typescript` 6). The mapper loads
  TypeScript 7.1's parser API by the name `typescript`, so the app keeps that name as an npm alias
  of tsrs, versioned with the root `tsrs` through the pnpm catalog. tsrs supports mappers since
  oxc-project/tsrs#883: `tsrs --noEmit --runExternalCode` for the CLI, and
  `TSRS_LINT_RUN_EXTERNAL_CODE=1` for oxlint's type-aware run, set by a `scripts/oxlint` wrapper that
  `pnpm lint` and the VS Code oxc extension both run. `check` becomes a tsrs run over the
  app; `.ts` files that import components get real component types in lint too. First prove
  `@vue/content-mapper` works with tsrs (the fix was tested with the third-party `vize` mapper); if
  it does not, stop and report with options.
- **Touches:** `apps/desktop/tsconfig*.json`, `apps/desktop/src/vue-shim.d.ts` (deleted),
  `apps/desktop/package.json`, `apps/desktop/vite.config.ts`, `package.json`, `pnpm-workspace.yaml`,
  `scripts/oxlint`, `.vscode/settings.json`, `docs/adr/0001-ui-framework.md`, `CONTRIBUTING.md`,
  `AGENTS.md`, `docs/prd/01-foundation.md`, `docs/plans/01-foundation.md`
- **Tests:** Each probe fails `pnpm verify` before revert: a wrong prop type passed in a template, an
  unknown component in a template, a typo in a template expression, a type error in
  `<script setup>`, an import of a missing `.vue` file from a `.ts` file, and a wrong prop in
  `mount()` in a `.ts` test. The editor's oxlint language server still reports type-aware rules
  (for example `no-floating-promises`). A test fails when the `typescript` alias and the root `tsrs`
  resolve to different versions.
- **Done when:** `pnpm verify` and CI pass with no `vue-tsc`, no shim and no TypeScript compiler
  (`apps/desktop`'s `typescript` is an npm alias of tsrs, which the mapper requires), and every probe
  above fails as expected.
