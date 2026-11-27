# Plan 15: Aggregator

PRD: [15 Aggregator](../prd/15-aggregator.md)\
Milestone: [15 Aggregator](https://github.com/atlowChemi/nakama/milestone/15)

### AGG-P1 · Probe: headless Claude Code run

- **Issue:** [#106](https://github.com/atlowChemi/nakama/issues/106)
- **Kind:** probe
- **Stage:** M9
- **Blocked by:** none
- **Build:** Run Claude Code headless with a chosen small model, a restricted MCP configuration (only
  Nakama's aggregator tools), no other tools, and a structured prompt. Record: hooks it fires and how
  to recognize its session, token usage reported, run time, and failure modes.
- **Touches:** `docs/probes/AGG-P1-headless-run.md`
- **Tests:** Recorded runs.
- **Done when:** The write-up confirms the runner's command line and how its session is identified
  (spec question Q12).

### AGG-1 · Digest builder

- **Issue:** [#107](https://github.com/atlowChemi/nakama/issues/107)
- **Kind:** task
- **Stage:** M9
- **Blocked by:** SUM-4
- **Build:** A size-capped digest from changed sessions' previews and plans, branches, the workstream
  model and recent GitHub and Linear changes, with no transcript text or tool output.
- **Touches:** `crates/nakama-core/src/aggregator/digest*`
- **Tests:** PRD 15 AC-1.
- **Done when:** Digests are produced for fixture states within the cap.

### AGG-2 · Aggregator-only MCP tools

- **Issue:** [#108](https://github.com/atlowChemi/nakama/issues/108)
- **Kind:** task
- **Stage:** M9
- **Blocked by:** MCP-2, SUM-1
- **Build:** Tools for notes, link proposals and phase proposals (per the Q11 answer), callable only
  with the aggregator's identity, writing Inferred facts.
- **Touches:** `crates/nakama-schema/**`, `crates/nakama-helper/src/mcp/**`, `crates/nakama-core/src/workstreams/**`
- **Tests:** PRD 15 AC-5.
- **Done when:** The aggregator can write inferences and ordinary sessions cannot.

### AGG-3 · Runner and cost limits

- **Issue:** [#109](https://github.com/atlowChemi/nakama/issues/109)
- **Kind:** task
- **Stage:** M9
- **Blocked by:** AGG-1, AGG-2, AGG-P1, USG-1
- **Build:** Debounced triggers after `turn.finished` and manual Refresh; exclusion of the aggregator's
  own session and events; hourly cap; skip above the 5-hour threshold or when unknown; off switch and
  model setting; last run and skip reason recorded.
- **Touches:** `crates/nakama-core/src/aggregator/runner*`, Settings
- **Tests:** PRD 15 AC-2 to AC-4, AC-6 and AC-7 with a fake runner and clock.
- **Done when:** Runs happen only within the limits.

### AGG-4 · Summary integration

- **Issue:** [#110](https://github.com/atlowChemi/nakama/issues/110)
- **Kind:** task
- **Stage:** M9
- **Blocked by:** AGG-3, SUM-5, SUM-D1
- **Build:** Aggregator's notes, "Aggregator updated <age>", Refresh, skip and failure reasons, and
  confirm and dismiss controls as designed in SUM-D1.
- **Touches:** `apps/desktop/src/screens/summary/**`
- **Tests:** Notes rendering; confirm turns a fact into User; dismiss hides it permanently; controls
  hidden when off.
- **Done when:** Summary shows and manages the aggregator's output.

### AGG-5 · Aggregator on the Usage screen

- **Issue:** [#111](https://github.com/atlowChemi/nakama/issues/111)
- **Kind:** task
- **Stage:** M9
- **Blocked by:** AGG-3, USG-6
- **Build:** The aggregator's consumption listed as its own session on the Usage screen.
- **Touches:** `crates/nakama-core/src/usage/**`, `apps/desktop/src/screens/usage/**`
- **Tests:** Aggregator tokens appear in totals and are labelled.
- **Done when:** PRD 10 FR-15 is met.
