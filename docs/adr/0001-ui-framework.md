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
- **Type checking** of `.vue` files uses `vue-tsc` in the `check` script, alongside the generated
  types in `packages/schema-ts` and the tauri-specta bindings.
- **Lint and format coverage** (measured in FND-1 with oxlint 1.95.0 and oxfmt 0.80.0):
  - oxfmt formats the whole single-file component: `<script>`, `<template>` and `<style>`.
  - oxlint lints only the `<script>` block. Its Vue plugin has 13 rules, all about script-level APIs
    (props, emits, compiler macros); it does not lint templates, so for example a `v-for` without a
    `:key` passes.
  - Consequences: keep logic in plain `.ts` composables, which are fully linted; keep templates thin;
    rely on `vue-tsc` (FND-3) to type-check templates; and review template conventions in code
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
