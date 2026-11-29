# 1. UI framework: Vue 3

- **Status:** accepted
- **Issue:** FND-D1 ([#2](https://github.com/atlowChemi/nakama/issues/2))

## Context

The spec leaves the webview's UI framework open. It must run in WKWebView on the minimum supported
macOS (macOS 15, so Safari 18-level WebKit), consume the TypeScript types and typed Tauri commands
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
- **Type checking** (FND-5) is split by file type:
  - `.ts` files are type-checked by oxlint itself (`options.typeAware` and `options.typeCheck` in
    `.oxlintrc.json`), on tsrs, the Oxc project's Rust port of the TypeScript 7.1 checker. Type
    errors fail `pnpm lint` like any other lint error, and the type-aware rules (for example
    `no-floating-promises` and `no-misused-promises`) run on the same types. Every tsconfig follows
    TypeScript 7's rules (no `baseUrl` and no other option TypeScript 6 deprecated). There is no
    separate `tsc --noEmit`.
  - tsrs does not type-check `.vue` files, and the type-aware rules do not run on their `<script>`
    blocks. So `vue-tsc --build` in the `check` script still type-checks the whole app, `.vue`
    templates and props as well as `.ts`. That is the only reason the app keeps the `typescript`
    package (6.x, a peer of `vue-tsc`). It stays until Vue's TypeScript 7 support is stable.
  - In the meantime a `*.vue` module declaration (`src/vue-shim.d.ts`) lets tsrs accept `.vue`
    imports from `.ts` files. It would also hide an import of a missing `.vue` file, so `check`
    runs `vue-tsc` on `tsconfig.check.json`, which is the app's config without the shim. The shim
    goes once tsrs type-checks Vue files for oxlint through TypeScript 7.1 content mappers
    ([oxc-project/tsrs#876](https://github.com/oxc-project/tsrs/issues/876)).
  - The schema-ts type tests run on tsrs too, as Vitest's `typecheck.checker`. They check the
    package's whole program, so a type error in `src/index.ts` or `tests/samples.ts` fails them as
    well.
- **Lint and format coverage** (measured in FND-1 with oxlint 1.95.0 and oxfmt 0.80.0):
  - oxfmt formats the whole single-file component: `<script>`, `<template>` and `<style>`.
  - oxlint lints only the `<script>` block. Its Vue plugin has 13 rules, all about script-level APIs
    (props, emits, compiler macros); it does not lint templates, so for example a `v-for` without a
    `:key` passes.
  - oxlint lints the `<script>` block without type information (FND-5): its ordinary rules run
    there, but the type-aware rules do not, so for example a floating promise in `<script setup>`
    passes `pnpm lint`.
  - Consequences: keep logic, and all async logic, in plain `.ts` composables, which are fully
    linted with types; keep templates thin;
    rely on `vue-tsc` (FND-3, FND-5) to type-check templates; and review template conventions in code
    review. Adding ESLint with `eslint-plugin-vue` only for templates is possible later, but would
    add a second linter against the oxlint convention, so it needs its own decision.
- **Testing** uses Vitest with Vue Test Utils for components, and the same axe checks as every
  screen (PRD 06).
- **Routing and state** (for example Vue Router and plain composables or Pinia) are chosen in FND-3,
  keeping state close to the typed Tauri events.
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
