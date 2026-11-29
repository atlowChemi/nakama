# Agent instructions

- Work is tracked on GitHub. Pick an open, unblocked issue from the current stage (`stage:M1`, then
  `stage:M2`, …), assign it, and comment there as you go. One issue is one pull request; its
  description says `Closes #<issue>`. The milestone names the plan in `docs/plans/` it comes from.
- An issue with sub-issues is done when all of its sub-issues are closed; work the sub-issues.
- The spec's technical decisions are settled. If one looks wrong or underspecified, add an entry to
  `docs/spec-questions.md` instead of changing the design in code.
- Issues labelled `kind:decision` need the maintainer's sign-off in an ADR under `docs/adr/`. Do not
  pick an option yourself.
- A `kind:probe` issue produces a write-up in `docs/probes/`, not product code. Throwaway scripts go
  under `docs/probes/scripts/`.
- pnpm is the entry point (`pnpm lint`, `pnpm format`, `pnpm test`, `pnpm codegen`). Warnings are
  errors for oxlint and clippy.
- Never hand-edit generated files (JSON Schema, TypeScript types): change the Rust types in
  `nakama-schema` and run `pnpm codegen`.
- Keep logic, and all async logic, in `.ts` composables, not in a `.vue` `<script>` block: oxlint
  lints `<script>` blocks without type information, so the promise rules (`no-floating-promises`,
  `no-misused-promises`) never see them. `pnpm check` type-checks `.vue` files with tsrs through
  `@vue/content-mapper`.
- `apps/desktop`'s `typescript` dependency is an npm alias of tsrs, which the Vue content mapper
  requires. Its version and the root `tsrs` are two entries of the pnpm catalog in
  `pnpm-workspace.yaml`; bump both. Run oxlint through `scripts/oxlint`, which sets
  `TSRS_LINT_RUN_EXTERNAL_CODE=1`; plain `oxlint` rejects the app's tsconfig.
- Without TypeScript 6, the Vue compiler resolves types that `defineProps<…>()` or
  `defineEmits<…>()` expand only from relative imports: declare the props type in the app (its
  properties may use package types).
- Plain CSS with tokens only. No Tailwind, no CSS-in-JS, no fonts or scripts loaded from the network.
- Fixtures from real sessions must be stripped of prompts, paths, repo names and other private data.
