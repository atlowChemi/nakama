# Contributing to Nakama

Thanks for your interest. Nakama is a personal project, built for interest and learning and
maintained in spare time. Issues and pull requests are welcome, but there is no promise of review
times, merges or support. It is also early: the product is specified and planned, and code is being
written milestone by milestone. This guide covers how work is organized and what a good pull request
looks like.

## How work is organized

The documents say what to build; GitHub tracks who is building it and where it stands.

1. **PRDs** in [docs/prd/](docs/prd/) describe each capability: goal, user stories, functional
   requirements, acceptance criteria, scope and dependencies.
2. **Plans** in [docs/plans/](docs/plans/) break each PRD into tasks. Each plan is a **GitHub
   milestone**, and each task (id such as `ING-3`) is an **issue** in that milestone. A task that
   ships in smaller pieces has **sub-issues**.
3. **Delivery stages** (`stage:M1` for the first end-to-end loop, then `stage:M2`, …) are labels,
   because one stage spans several plans. [docs/plans/README.md](docs/plans/README.md) explains each
   stage. Work on the earliest open stage first.
4. **Dependencies** between tasks are GitHub "blocked by" links. Pick issues that nothing open
   blocks.
5. **The [Nakama v1 project](https://github.com/users/atlowChemi/projects/2)** on GitHub holds every issue and its status. Assign yourself before
   starting, and keep the discussion on the issue.
6. **Kinds:** `kind:task` builds something; `kind:probe` is a short experiment that tests an
   assumption before the feature that depends on it, written up in [docs/probes/](docs/probes/);
   `kind:decision` records a choice the spec leaves open as an ADR in [docs/adr/](docs/adr/), which
   the maintainer signs off; `kind:design` adds a missing screen to the design.

The spec's technical decisions are settled. If you think one is wrong or underspecified, do not work
around it in code: add an entry to [docs/spec-questions.md](docs/spec-questions.md) with your
reasoning, in a pull request of its own.

## Pull requests

- **One issue per pull request.** Put the task id in the title, for example
  `feat(ingest): socket server with schema validation (ING-3)`, and `Closes #<issue>` in the
  description.
- **Conventional commits** for commit messages and PR titles: `feat`, `fix`, `docs`, `test`,
  `refactor`, `chore`, `ci`, with a scope where it helps.
- **Tests prove the task's done condition.** Each plan task lists the tests that show it works; the
  pull request adds them.
- **Update the docs you touch.** If behaviour differs from the PRD, update the PRD in the same pull
  request and say why in the description.
- **Keep it reviewable.** If a task grows past a few hundred lines of non-generated code, split it
  and update the plan.
- **Every change goes through a pull request, and CI must pass.** `main` is protected for everyone,
  admins included: it accepts only merges whose required checks passed (`Verify JS (Linux)`,
  `Verify Rust (macOS)` and `Tauri build`), and blocks force-pushes. The two Verify jobs run
  `pnpm verify:js` on Linux and `pnpm verify:rust` on macOS, which together are `pnpm verify`; the
  macOS job also checks release builds and that generated files are current, and `Tauri build`
  builds a debug `.dmg` of the app. Run `pnpm verify` before pushing.
- **Every CI run has a debug `.dmg`** of the app as an artifact (`nakama-debug-<commit>`, kept 14
  days), so a bug can be reproduced with the exact build. It includes the webview's developer
  tools. It is signed ad hoc, not with a Developer ID yet, so open it with right-click › Open the
  first time, or run `xattr -dr com.apple.quarantine /Applications/Nakama.app`.

## Tooling

pnpm is the single entry point for both JavaScript and Rust.

| Task           | Command                              | Runs                                                       |
| -------------- | ------------------------------------ | ---------------------------------------------------------- |
| Install        | `pnpm install`                       | JS packages, the pinned Rust toolchain and crates          |
| Verify         | `pnpm verify`                        | Everything CI runs: lint, format, type check, tests        |
| Verify halves  | `pnpm verify:js`, `pnpm verify:rust` | What CI's Linux and macOS jobs run                         |
| Lint           | `pnpm lint`                          | oxlint, type-aware and type-checking `.ts`, and clippy     |
| Fix lint       | `pnpm lint:fix`                      | oxlint and clippy fixes                                    |
| Format         | `pnpm format`                        | oxfmt (code, Markdown, JSON, YAML) and rustfmt, check only |
| Fix formatting | `pnpm format:fix`                    | oxfmt and rustfmt, write                                   |
| Type check     | `pnpm check`                         | tsrs over the whole app, `.vue` and `.ts`                  |
| Test           | `pnpm test`                          | `cargo test`, `vitest run` and the story tests in WebKit   |
| Story tests    | `pnpm test:stories`                  | Every Storybook story as a test in WebKit, both themes     |
| Storybook      | `pnpm storybook`                     | The component workbench at http://localhost:6006           |
| Install WebKit | `pnpm install:webkit`                | Playwright's WebKit, once, for the story tests             |
| Run the app    | `pnpm dev`                           | The Tauri app with hot reload (`pnpm tauri dev`)           |
| Build the app  | `pnpm build`                         | A release `.app` and `.dmg` for Apple Silicon              |
| Tauri CLI      | `pnpm tauri …`                       | Any Tauri CLI command, run in `apps/desktop`               |
| Generate types | `pnpm codegen`                       | JSON Schema, TypeScript types and Tauri bindings from Rust |

`verify`, `lint`, `format` and `test` are [pnpm pipelines](https://pnpm.io/cli/pipeline) defined in
`pnpm-workspace.yaml`: their tasks (`lint:js`, `lint:rust`, …) run in parallel, Cargo tasks one at a
time, and unchanged results come from pnpm's cache. Run a single task with `pnpm run lint:rust`.

`test:js` is one `vitest run` at the root: every folder under `apps/` and `packages/` is a
[Vitest project](https://vitest.dev/guide/projects) with its own config and name (`desktop`, and
`schema-ts`, which runs no code: it type-checks its `*.test-d.ts` tests with tsrs, over the
package's whole program, so a type error in `src/index.ts` or `tests/samples.ts` fails it too). A new package joins automatically;
give it a Vite or Vitest config with a `test.name`. Run one project with `pnpm exec vitest run --project desktop`.

Every type check runs on [tsrs](https://github.com/oxc-project/tsrs) (a Rust port of the
TypeScript 7 checker); there is no TypeScript compiler (`tsc` or `vue-tsc`). oxlint runs with `typeAware` and `typeCheck`
on, so a type error in a `.ts` file fails `pnpm lint`, and the type-aware rules (such as
`typescript/no-floating-promises`) see real types. `pnpm check` runs `tsrs --noEmit` over the whole
app. It reads `.vue` files through Vue's TypeScript 7.1 content mapper (`@vue/content-mapper`, set in
`apps/desktop/tsconfig.app.json`), so templates, props and `<script setup>` are type-checked, with
errors at the `.vue` source; templates are strict, so an unknown component or prop fails. A `.ts`
file that imports a component sees its real props in `pnpm lint` too. Content mappers are external
code that tsrs runs only when asked: `pnpm check` passes `--runExternalCode`, and oxlint needs
`TSRS_LINT_RUN_EXTERNAL_CODE=1`, which `scripts/oxlint` sets before running the workspace oxlint.
`pnpm lint` runs that wrapper; run it by hand instead of `pnpm exec oxlint`, which makes tsrs reject
the tsconfig. In `.vue` files oxlint lints the `<script>` block without type information: its other
rules run, but the type-aware rules do not, so a floating promise there passes. Keep async logic in
`.ts` composables. The app's `typescript` dependency is an npm alias of tsrs, because the mapper
loads TypeScript 7.1's parser API by that name. Both versions live in the pnpm catalog in
`pnpm-workspace.yaml` (`tsrs` and `typescript`); bump them together, or
`apps/desktop/tests/tsrs-alias.test.ts` fails. Write tsconfigs to
TypeScript 7's rules: no `baseUrl` or other option TypeScript 6 deprecated. Every project's tsconfig extends
the root `tsconfig.base.json`, which holds the shared target and strictness flags; change them there.

**Editor.** In VS Code, install the recommended oxc extension (`oxc.oxc-vscode`). The committed
`.vscode/settings.json` points it at `scripts/oxlint` (`oxc.path.oxlint`), so its language server
gets `TSRS_LINT_RUN_EXTERNAL_CODE=1` and runs the type-aware rules, such as `no-floating-promises`.
Without it, every file shows only a `tsconfig-error` about `--runExternalCode`. The language server
reports lint rules, not type errors; run `pnpm check` or `pnpm lint` for those. Other editors can run
`scripts/oxlint --lsp` the same way.

### Components and stories

Every component ships with a story: a `*.stories.ts` file next to it, in Storybook's CSF format,
written in TypeScript with Vue's `h()` (no template strings), so `pnpm lint` and `pnpm check`
type-check it. Cover each state the component can be in, using made-up fixtures only. `pnpm storybook`
serves the workbench at http://localhost:6006, with a toolbar switch between the light and dark
themes (the app's own `data-theme`).

Storybook runs from `packages/ui` (`@nakama/ui`, [ADR 0002](docs/adr/0002-ui-package.md)) and
shows the package's components and the app's screens together. Generic components and their
stories live in `packages/ui/src`; screen stories stay beside their screens in `apps/desktop/src`.
What the app's screen stories need from the app (its router) is set up in
`apps/desktop/.storybook/preview.ts`, which the package's `.storybook/main.ts` loads.

`pnpm test:stories` runs every story as a test in Playwright's WebKit, once per theme
([Vitest browser mode](https://vitest.dev/guide/browser/) through `@storybook/addon-vitest`,
configured in `packages/ui/vitest.stories.config.ts`). Playwright's WebKit is the same engine as
the app's WKWebView but not the same build: Playwright 1.65 ships WebKit 27.2, newer than the
Safari 26.0 WKWebView of macOS 26, the oldest the app supports, so a feature that only newer WebKit
has can pass here and still fail in the app. Check `build.target` (`safari26`) and the platform's
release notes for anything recent. For example, the tooltip's CSS anchor positioning
(`anchor-name`, `position-area`, `position-try-fallbacks`) shipped in Safari 26.0, but it was
checked only in the macOS 26.4 WKWebView, not on 26.0 itself. The story tests are part of
`pnpm test` and `pnpm verify`, one Vitest run at a time (the `vitest` concurrency group in
`pnpm-workspace.yaml`). A story fails when:

- it throws while rendering, or its `play` function fails;
- axe finds a violation (`@storybook/addon-a11y` with `a11y.test: 'error'`, `region` on: every
  story renders inside a `<main>`, as screens do, unless it brings its own landmarks);
- a control misses Q31 once the story and its `play` function are done (checked after every
  story in `packages/ui/.storybook/preview.ts`): a hit area under 44 px either way, measured with
  `elementFromPoint` so padding and `::before` extensions count; a hit area overlapping another's;
  or a control drawn over another. A control known to be too small is exempted in its story with
  `parameters: { hitAreas: { exempt: ['<selector>'] } }` and a comment naming its issue; an
  exemption that no longer matches a too-small control fails, so it is removed with the fix.
  `hitAreas: false` turns the check off for a story with nothing to settle on;
- a layout check in its `play` function fails. `packages/ui/src/test-utils/layout.ts` has the ones
  happy-dom cannot do, such as overlapping boxes checked in every frame of a change, and rows that
  must not move.

Stories talk to a faked backend (`src/test-utils/backend.ts`), which throws on any command a
story did not set up. Components with stories need no happy-dom axe test; keep happy-dom axe
checks for states no story shows, with `AXE_TIMEOUT_MS`.

Checks that need a real browser but are not stories (screenshots, for example) go in
`*.webkit.test.ts` files, which `pnpm test:stories` runs and `pnpm test:js` skips. Install WebKit
once with `pnpm install:webkit`; CI caches it.

**New dependencies need the maintainer's explicit approval** (npm, Cargo or any other kind),
whoever adds them, people and coding agents alike. Ask first, in the issue or the pull request:
say why it is needed, its size and what it pulls in, and the alternatives, including writing the
code yourself. Upgrading an existing dependency does not need this.

Dependencies must have been published at least two weeks before they are added: pnpm enforces it
(`minimumReleaseAge` in `pnpm-workspace.yaml`). The exclusions there are exact versions that
predate the setting; drop each once it has aged.

You need Node 26 (`devEngines.runtime` in `package.json`; pnpm refuses any other major) and pnpm
12.23 or later. You do not need rustup: `pnpm install` installs the Rust version pinned in
`rust-toolchain.toml` (see [the FND-P1 probe](docs/probes/FND-P1-pnpm-cargo.md)).

Plain Cargo commands (`cargo test`, `cargo clippy`) work too; the Cargo workspace stays valid on its
own.

`pnpm codegen` writes every generated file from the Rust types:

- `schema/batch.schema.json`: the JSON Schema for the wire contract (schemars, `nakama-schema`).
- `schema/response.schema.json`: the JSON Schema for the response line the app writes back for a
  request.
- `packages/schema-ts/src/index.ts`: its TypeScript types, imported as `@nakama/schema-ts`
  (specta).
- `packages/schema-ts/tests/samples.ts`: real serde output for every event kind, a request and
  each response kind, which the schema-ts type tests in `pnpm test` type-check against those types.
- `apps/desktop/src/bindings.ts`: the app's typed Tauri commands and events (tauri-specta).

`pnpm test` fails when any of them is stale, and CI also regenerates them and fails on a diff.

Changing the wire contract also means updating `packages/schema-ts/tests/contract.test-d.ts` on
purpose. It pins every wire type exactly, and `pnpm codegen` never edits it, so `pnpm test` fails
until the change is written there by hand and can be reviewed.

Conventions:

- **Rust types are the single source of truth** for anything that crosses a process boundary.
  Never hand-write a TypeScript type or JSON Schema the schema crate can generate; run
  `pnpm codegen` and commit the output. CI fails if generated files are stale.
- **Plain CSS** with design tokens. No Tailwind, no CSS-in-JS.
- **No network access** at runtime except the GitHub and Linear APIs. No analytics, and no fonts or
  scripts from a CDN.
- **Agents are untrusted input.** Text from agents is rendered as text or sanitized markdown, never
  as HTML, and never becomes a UI control.

## Testing with real agents

Some behaviour can only be checked against a real Claude Code or OpenCode install. When you do:

- Work on a copy of your config, or let Nakama's installer back it up first.
- Strip prompts, file paths, repository names and anything private from fixtures before you commit
  them. Fixtures live next to the tests that use them.

## Reporting bugs and proposing features

Use the issue templates. For a bug, include your macOS version, the Claude Code or OpenCode version,
and what Nakama's integration health screen shows.

## Code of conduct

Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md).

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
