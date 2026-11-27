# Plan 18: Docs site

PRD: [18 Docs site](../prd/18-docs-site.md)\
Milestone: [18 Docs site](https://github.com/atlowChemi/nakama/milestone/18)

### DOC-D1 · Decision: site generator

- **Issue:** [#125](https://github.com/atlowChemi/nakama/issues/125)
- **Kind:** decision
- **Stage:** parallel
- **Blocked by:** none
- **Build:** ADR choosing the generator (PRD 18 open options), how it uses the app's tokens and fonts,
  and the domain plan until the name probe ends.
- **Touches:** `docs/adr/0004-docs-site.md`
- **Tests:** None (decision record).
- **Done when:** The maintainer has approved the ADR.

### DOC-1 · Site skeleton and Cloudflare Workers deploy

- **Issue:** [#126](https://github.com/atlowChemi/nakama/issues/126)
- **Kind:** task
- **Stage:** parallel
- **Blocked by:** DOC-D1, FND-1
- **Build:** `site/` with the chosen generator in the pnpm workspace; plain CSS with the app's tokens;
  Wrangler config for static assets on Workers; GitHub Actions deploying `main` to production and pull
  requests to previews; link checking; oxlint and oxfmt coverage.
- **Touches:** `site/**`, `.github/workflows/site.yml`
- **Tests:** PRD 18 AC-1, AC-3 and AC-5.
- **Done when:** A placeholder home page is live and previews work on pull requests.

### DOC-2 · Get started, guides and privacy

- **Issue:** [#127](https://github.com/atlowChemi/nakama/issues/127)
- **Kind:** task
- **Stage:** M5
- **Blocked by:** DOC-1
- **Build:** Pages for what Nakama is (personal project, local only, no SLA), install, connect, first
  session, replies, usage, troubleshooting (managed settings, messaging unavailable), privacy model and
  uninstall.
- **Touches:** `site/src/content/**`
- **Tests:** axe on every page in both themes; pages work at 375 px.
- **Done when:** A new user can install and connect from the site alone.

### DOC-3 · Generated reference

- **Issue:** [#128](https://github.com/atlowChemi/nakama/issues/128)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** DOC-1, MCP-2, HKH-2
- **Build:** Reference pages generated at build time from the JSON Schemas (MCP tools, panel kinds,
  `nakama push`) and from the helper's allowlist (captured fields per hook), with a drift check.
- **Touches:** `site/scripts/**`, `site/src/content/reference/**`
- **Tests:** PRD 18 AC-2.
- **Done when:** Reference pages build from generated sources.

### DOC-4 · Contributor pages

- **Issue:** [#129](https://github.com/atlowChemi/nakama/issues/129)
- **Kind:** task
- **Stage:** parallel
- **Blocked by:** DOC-1
- **Build:** Architecture overview and pages that render or link `CONTRIBUTING.md`, `docs/prd` and
  `docs/plans`.
- **Touches:** `site/src/content/contribute/**`
- **Tests:** Link check covers them.
- **Done when:** Contributors can find the process and plans from the site.

### DOC-5 · Design screenshots

- **Issue:** [#130](https://github.com/atlowChemi/nakama/issues/130)
- **Kind:** task
- **Stage:** parallel
- **Blocked by:** none
- **Build:** Export each design board, dark and light, as images into `docs/design/` for the README and
  site, with the canvas boards they came from.
- **Touches:** `docs/design/**`, `README.md`
- **Tests:** None.
- **Done when:** The README shows the Home screen and links the rest.
