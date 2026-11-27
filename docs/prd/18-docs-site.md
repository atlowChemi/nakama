# PRD 18: Docs site

_Not in the product spec; added at the maintainer's request for the public repository._

## Goal

A public documentation site, deployed to Cloudflare Workers from this repository, explains what
Nakama does, how to install and connect it, exactly what it captures, and how to build on it (MCP
panels, `nakama push`) and contribute.

## User stories

- As a prospective user, I understand what Nakama does, what it never does, and that it is a personal
  project with no support commitment.
- As a user, I follow install, connect and troubleshooting guides.
- As a privacy-minded user, I read exactly which fields Nakama captures from each hook.
- As an agent or script author, I find the MCP tool and panel reference, always matching the app.
- As a contributor, I find the architecture, PRDs, plans and how to contribute.

## Functional requirements

- **FR-1** The site source lives in `site/` in the pnpm workspace, uses plain CSS with the app's
  tokens and fonts, and is linted and formatted with oxlint and oxfmt.
- **FR-2** It deploys to Cloudflare Workers (static assets) with Wrangler from GitHub Actions: `main`
  to production, pull requests to preview URLs. Secrets live only in GitHub Actions.
- **FR-3** Content, organized by purpose: get started (install, connect, first session), guides
  (replies, usage, panels, workstreams, troubleshooting such as managed settings and "messaging
  unavailable"), reference (MCP tools, panel kinds, `nakama push`, settings, the captured-fields
  list), and explanation (architecture, privacy model, the name).
- **FR-4** The reference for MCP tools and panel kinds is generated from the JSON Schemas (PRD 02), so
  it cannot drift. The captured-fields page is generated from the helper's allowlist (PRD 04).
- **FR-5** Contributor pages render `docs/prd`, `docs/plans` and `CONTRIBUTING.md`, or link to them on
  GitHub.
- **FR-6** Design screenshots (dark and light) are exported from the design canvas into the repo for
  use on the site and in the README.
- **FR-7** No third-party analytics or trackers (consistent with the app's privacy principle; spec
  question Q25).
- **FR-8** Accessible (axe clean), fast, and readable on a phone.
- **FR-9** The site states that Nakama is a personal project built for interest and learning, runs
  only locally, and comes with no SLA (matching `SECURITY.md`).

## Acceptance criteria

- **AC-1** A pull request touching `site/` gets a preview URL from CI; merging to `main` deploys to
  production.
- **AC-2** Changing a panel kind in the schema crate changes the generated reference page in the same
  pull request (drift check).
- **AC-3** Internal links are checked in CI; a broken link fails the build.
- **AC-4** axe reports no violations on every page in both themes; pages work at 375 px wide.
- **AC-5** Pages load no third-party scripts (checked by a test over the built HTML).

## Out of scope

- A blog, a forum, or anything that needs a server beyond static assets.

## Dependencies

- PRD 01 (workspace, tooling). The generated reference needs PRD 02 and PRD 12; the captured-fields
  page needs PRD 04. Everything else can start right away.

## Untested assumptions it depends on

- **Name:** the domain depends on whether Nakama is free enough as a name (shared with PRD 17).

## Open options

- **Site generator:** Astro with Starlight (docs-first, fast static output, the maintainer already
  uses Astro; Starlight brings its own styles to adapt), plain Astro (full control of the CSS, more
  to build), VitePress (simple, Vue-based), or mdBook (Rust-native, minimal theming). Decide in an ADR.
- **Domain:** a custom domain once the name probe is done, or a `workers.dev` subdomain until then.

## Open questions

- Q25 (site domain and analytics).
