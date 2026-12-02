# 1. UI framework: Vue 3

- **Status:** accepted
- **Issue:** FND-D1 ([#2](https://github.com/atlowChemi/nakama/issues/2))

## Context

The spec leaves the webview's UI framework open. It must run in WKWebView on the minimum supported
macOS (macOS 26, so Safari 26-level WebKit), consume the TypeScript types and typed Tauri commands
generated from the Rust schema, work with plain CSS and design tokens, and suit a UI that updates
many times a second (Home, the Agents list, live conversations) with long virtualized lists. The
options and their tradeoffs are listed in [PRD 01](../prd/01-foundation.md).

## Decision

Vue 3 with TypeScript, using single-file components and the Composition API.

## Consequences

- **Reactivity fits the live feed.** Vue's fine-grained reactivity updates only what changed, so
  ticking times and status changes do not re-render whole screens.
- **Plain CSS fits naturally.** Component styles go in `<style scoped>` blocks using the design
  tokens as CSS custom properties; no CSS-in-JS or utility framework.
- **Type checking** runs on tsrs, the Oxc project's Rust port of the TypeScript 7.1 checker, for
  every file type (FND-5, FND-6). There is no TypeScript compiler (no `tsc` and no `vue-tsc`);
  the app's `typescript` dependency is an npm alias of tsrs, which the Vue content mapper requires.
  - `.vue` files reach tsrs through Vue's official TypeScript 7.1 content mapper,
    `@vue/content-mapper`, declared in `apps/desktop/tsconfig.app.json` (`contentMappers`). The
    mapper turns each component into TypeScript, so templates, props and `<script setup>` are
    checked, and errors point at the `.vue` source. Content mappers are external code, so tsrs runs
    them only when asked: `--runExternalCode` on the CLI, `TSRS_LINT_RUN_EXTERNAL_CODE=1` for
    oxlint. `scripts/oxlint` sets the variable and runs the workspace oxlint; `pnpm lint` and the
    VS Code oxc extension (`oxc.path.oxlint` in `.vscode/settings.json`) both run it. Without the
    variable, tsrs rejects the tsconfig and the run fails, so checking cannot be skipped silently.
  - The mapper parses scripts through TypeScript 7.1's `typescript/ast` and `typescript/sync`
    modules, resolved from the app's folder. tsrs ships the same modules, so the app's `typescript`
    dependency is tsrs under an npm alias. Its version is the `typescript` entry of the pnpm catalog
    in `pnpm-workspace.yaml`, beside the `tsrs` entry the root uses: pnpm cannot point an alias at a
    catalog entry, so the version is written twice there, and `apps/desktop/tests/tsrs-alias.test.ts`
    fails when the two differ. Swapping the alias for the real `typescript` 7.1 package would also
    work.
  - Templates are strict: Vue language tools 4 always check unknown components and unknown props.
    `data-*` attributes stay allowed through the mapper's `dataAttributes` option.
  - `.ts` files are type-checked by oxlint itself (`options.typeAware` and `options.typeCheck` in
    `.oxlintrc.json`). Type errors fail `pnpm lint` like any other lint error, and the type-aware
    rules (for example `no-floating-promises` and `no-misused-promises`) run on the same types.
    A `.ts` file that imports a component sees its real props, so a wrong prop in a `mount()` call
    fails `pnpm lint`. oxlint reports type errors only in the files it lints, which are not `.vue`
    files.
  - `pnpm check` runs `tsrs --noEmit` over the app (`tsconfig.app.json`, with the mapper) and over
    the build and test config (`tsconfig.node.json`), so it reports type errors in `.vue` and `.ts`
    files alike.
  - Every tsconfig follows TypeScript 7's rules (no `baseUrl` and no other option TypeScript 6
    deprecated).
  - The schema-ts type tests run on tsrs too, as Vitest's `typecheck.checker`. They check the
    package's whole program, so a type error in `src/index.ts` or `tests/samples.ts` fails them as
    well.
  - The Vue compiler (`@vue/compiler-sfc`, in Vite and Vitest) resolves the types that
    `defineProps<…>()` and `defineEmits<…>()` import through TypeScript 6's JavaScript API, which
    neither tsrs nor TypeScript 7 has. `vite.config.ts` gives it Node's file system, so types from
    relative imports resolve. A type from a package that the compiler must expand (the whole props
    type, or one intersected into it) fails the build with `ts.findConfigFile is not a function`;
    declare such a props type in the app instead. A package type used as one prop's type is fine.
  - `@vue/content-mapper` is an alpha (4.0.0-alpha). If an upgrade misreports a template, pin the
    previous version; a false positive fails `pnpm check`, it never passes an error.
- **Lint and format coverage** (measured in FND-1 with oxlint 1.95.0 and oxfmt 0.80.0):
  - oxfmt formats the whole single-file component: `<script>`, `<template>` and `<style>`.
  - oxlint lints only the `<script>` block. Its Vue plugin has 13 rules, all about script-level APIs
    (props, emits, compiler macros); it does not lint templates, so for example a `v-for` without a
    `:key` passes.
  - oxlint lints the `<script>` block without type information (FND-5): its ordinary rules run
    there, but the type-aware rules do not, so for example a floating promise in `<script setup>`
    passes `pnpm lint`. The content mapper does not change this: tsrs type-checks the block in
    `pnpm check`, but lint rules never run on mapped files (FND-6).
  - Consequences: keep logic, and all async logic, in plain `.ts` composables, which are fully
    linted with types; keep templates thin;
    rely on `pnpm check` (tsrs with Vue's content mapper, FND-6) to type-check templates; and review
    template conventions in code review. Adding ESLint with `eslint-plugin-vue` only for templates is possible later, but would
    add a second linter against the oxlint convention, so it needs its own decision.
- **Testing** uses Vitest with Vue Test Utils for components, and the same axe checks as every
  screen (PRD 06).
- **Routing and state** (for example Vue Router and plain composables or Pinia) were left open by
  FND-3. SHL-2 chose:
  - **Vue Router 4** with hash history. Routes are fragments of the app's one page
    (`#/agents/<source>/<id>`), so the popover, notifications and search open them by name.
  - **v4, not v5:** v5 adds file-based-routing build tooling as runtime dependencies the app does
    not use. The API is the same, so moving later is a version bump.
  - **State** stays in plain composables beside the typed Tauri events.
- **Vapor Mode.** Vue 3.6's Vapor Mode compiles components to direct DOM updates without a virtual
  DOM (similar to Solid), opt in per component with `<script setup vapor>`, and mixes with ordinary
  components. It suits Nakama's hot paths: Home's live lists, the Agents list and long
  conversations. On 2026-11-27 it is only in pre-releases (npm `latest` is 3.5.46; `rc` is
  3.6.0-rc.17). So:
  - Start on the latest stable Vue.
  - Write every component with `<script setup>` and the Composition API only (no Options API), so
    any component can switch to Vapor by adding one attribute.
  - Adopt Vapor for the hot-path components once 3.6 is stable, measured against the same component
    without it.
- **Docs site:** if the generator ADR (DOC-D1) picks a Vue-based generator, components can be shared;
  this is a factor in that decision, not a requirement.
