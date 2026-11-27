# Plan 16: Stats

PRD: [16 Stats](../prd/16-stats.md)\
Milestone: [16 Stats](https://github.com/atlowChemi/nakama/milestone/16)

### STA-1 · Stats computation

- **Issue:** [#112](https://github.com/atlowChemi/nakama/issues/112)
- **Kind:** task
- **Stage:** M10
- **Blocked by:** SYN-1, SYN-2
- **Build:** Pure functions over synced facts: headline numbers and deltas per period, heatmap levels,
  streaks (per the Q19 decision), personal bests, commits by repo with agent share, PR outcomes,
  co-authors, reviews in both directions.
- **Touches:** `crates/nakama-core/src/stats/**`
- **Tests:** PRD 16 AC-1 to AC-4 on a fixture history.
- **Done when:** All figures on the Stats design can be computed.

### STA-2 · Stats cache

- **Issue:** [#113](https://github.com/atlowChemi/nakama/issues/113)
- **Kind:** task
- **Stage:** M10
- **Blocked by:** STA-1
- **Build:** `stats_cache` refreshed hourly and on demand, with its age exposed to the UI.
- **Touches:** `crates/nakama-core/src/stats/cache*`
- **Tests:** PRD 16 AC-5 on a fake clock.
- **Done when:** The UI reads Stats from the cache.

### STA-3 · Stats screen

- **Issue:** [#114](https://github.com/atlowChemi/nakama/issues/114)
- **Kind:** task
- **Stage:** M10
- **Blocked by:** STA-2, SHL-2
- **Build:** The Stats screen as designed, with accessible charts.
- **Touches:** `apps/desktop/src/screens/stats/**`
- **Tests:** Rendering per sub-issue from fixtures; PRD 16 AC-6.
- **Done when:** All sub-issues are closed.
- **Sub-issues:**
  - STA-3a · Period switch and headline numbers ([#115](https://github.com/atlowChemi/nakama/issues/115))
  - STA-3b · Activity heatmap, streaks and personal bests ([#116](https://github.com/atlowChemi/nakama/issues/116))
  - STA-3c · Commits by repo, your pull requests and co-authors ([#117](https://github.com/atlowChemi/nakama/issues/117))
  - STA-3d · Reviews and the sources footnote ([#118](https://github.com/atlowChemi/nakama/issues/118))
