# Agent instructions

**Never add a new dependency (npm, Cargo or any other kind) without the maintainer's explicit
approval.** If one seems needed, stop and explain why, its size and what it pulls in, and the
alternatives, including writing the code yourself. Upgrading an existing dependency is not covered
by this rule.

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
- Never let the installer touch the real `~/.claude`, `~/.claude.json`, `~/.nakama` or support
  directory. Every agent run of a debug build (`pnpm tauri dev`, the built app) and every test that
  reaches the installer must set `NAKAMA_INSTALLER_HOME` to a temporary folder: Claude Code's
  config, `~/.nakama` and the install markers then all live inside it, and `CLAUDE_CONFIG_DIR` is
  ignored. Point `NAKAMA_DATA_DIR` and `NAKAMA_SOCKET` there too. Without it, a debug build edits
  the real home on purpose (the maintainer's own Connect) and warns about it on the review screen.
  Rust tests use `Paths::for_home` with a temporary directory instead.
- Every new component ships with a `*.stories.ts` story (CSF, `h()` render functions, fixtures
  only) covering its states. `pnpm test:stories` runs each story in Playwright's WebKit in both
  themes, with axe (`region` on), Q31's hit-area checks after every story (exempt a known gap
  per story with `parameters.hitAreas.exempt` and its issue) and the play function's layout checks
  (`packages/ui/src/test-utils/layout.ts`); prefer a story over a happy-dom test for anything that needs
  layout. It is Playwright's WebKit 27, not macOS 26's WKWebView: mind features newer than Safari 26.0. Install WebKit once with `pnpm install:webkit`. Storybook runs on port 6006
  (`pnpm storybook`); 1420 is `tauri dev`'s.
- An approved new dependency must also be at least two weeks old; pnpm's `minimumReleaseAge`
  enforces it.
- Generic UI (tokens, theme, base styles, status, time, tooltip, cards, empty states, masonry,
  sidebar parts) lives in `packages/ui` (`@nakama/ui`), consumed from source; screens, routing,
  the shell, Tauri bindings and backend composables stay in `apps/desktop` (ADR 0002). The package
  never imports the app or `@tauri-apps/*` (oxlint `no-restricted-imports`): pass data in through
  props, slots and events. Put a piece in the package when another screen could use it; a
  screen-specific composition stays with its screen.
- Plain CSS with tokens only. No Tailwind, no CSS-in-JS, no fonts or scripts loaded from the network.
- Fixtures from real sessions must be stripped of prompts, paths, repo names and other private data.
