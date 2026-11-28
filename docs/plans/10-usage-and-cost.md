# Plan 10: Usage and cost

PRD: [10 Usage and cost](../prd/10-usage-and-cost.md)\
Milestone: [10 Usage and cost](https://github.com/atlowChemi/nakama/milestone/10)

### USG-P1 · Probe: status line rate limits and wrapping

- **Issue:** [#68](https://github.com/atlowChemi/nakama/issues/68)
- **Kind:** probe
- **Stage:** M4
- **Blocked by:** none
- **Build:** On the owner's plan and current Claude Code version, log status line payloads from a CLI
  session and check whether `rate_limits` is present and its shape. Wrap the owner's existing status
  line command with a pass-through script and compare outputs. Check whether Desktop's Code tab runs
  the status line at all. Note, without adopting it, whether Claude's OAuth usage endpoint (used by
  prior art) would cover Desktop-only users (spec question Q14).
- **Touches:** `docs/probes/USG-P1-statusline.md`
- **Tests:** Recorded payloads (sanitized) and output comparisons.
- **Done when:** The write-up confirms the field and the wrapping approach, and answers the Desktop
  question (spec question Q14).

### USG-P2 · Probe: Codex `token_count` events

- **Issue:** [#69](https://github.com/atlowChemi/nakama/issues/69)
- **Kind:** probe
- **Stage:** M4
- **Blocked by:** none
- **Build:** Read `~/.codex/sessions/**/rollout-*.jsonl` from the installed Codex version; document the
  `token_count` event shape, `rate_limits` windows and durations, and token usage fields.
- **Touches:** `docs/probes/USG-P2-codex.md`, sanitized fixtures
- **Tests:** Fixtures committed for USG-3.
- **Done when:** The write-up fixes the parsing and window classification rules.

### USG-1 · Usage snapshots

- **Issue:** [#70](https://github.com/atlowChemi/nakama/issues/70)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** SCH-2, ING-2
- **Build:** Usage snapshot types in the schema crate; the `usage_snapshots` table with 90-day
  retention; latest window state per provider; freshness thresholds (last value with age, then
  unknown); a typed event for the UI.
- **Touches:** `crates/nakama-schema/**`, `crates/nakama-core/src/usage/**`
- **Tests:** Validation limits; freshness transitions on a fake clock.
- **Done when:** PRD 10 AC-5 passes with injected snapshots.

### USG-2 · Status line forwarder and installer target

- **Issue:** [#71](https://github.com/atlowChemi/nakama/issues/71)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** USG-1, USG-P1, INS-2
- **Build:** `nakama statusline`: send the usage snapshot, then run the original command with the same
  input and print its output; fast and fail-safe. The installer target that wraps the existing
  `statusLine` command and restores it on Disconnect, shown in the Connect review.
- **Touches:** `crates/nakama-helper/src/statusline*`, `crates/nakama-core/src/installer/targets/statusline*`
- **Tests:** PRD 10 AC-1 to AC-3.
- **Done when:** Claude limits appear in Nakama with the status line unchanged.

### USG-3 · Codex rollout watcher

- **Issue:** [#72](https://github.com/atlowChemi/nakama/issues/72)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** USG-1, USG-P2
- **Build:** File system watcher on the Codex sessions folder (no polling), incremental reads of new
  lines, `token_count` parsing, windows classified by duration, snapshots stored.
- **Touches:** `crates/nakama-core/src/usage/codex*`
- **Tests:** PRD 10 AC-4 with fixtures.
- **Done when:** Codex windows update live.

### USG-4 · Limits on screen

- **Issue:** [#73](https://github.com/atlowChemi/nakama/issues/73)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** USG-1, SHL-2, HOM-2
- **Build:** The Usage screen's Limits section (bars, elapsed tick, amber when ahead, projection text,
  source and age per provider) and Home's usage card.
- **Touches:** `apps/desktop/src/screens/usage/limits*`, `apps/desktop/src/screens/home/usage*`
- **Tests:** PRD 10 AC-6 (projection logic); rendering of unknown and stale states.
- **Done when:** Limits show on both screens.

### USG-5 · Token ledger and price table

- **Issue:** [#74](https://github.com/atlowChemi/nakama/issues/74)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** CNV-1, USG-3
- **Build:** Per session, model and day token counts from Claude transcript usage fields and Codex
  `token_count` events, storing counts only (per the Q1 decision); a bundled, versioned API price
  table; cost computation; unknown models flagged.
- **Touches:** `crates/nakama-core/src/usage/ledger*`, `crates/nakama-core/src/usage/prices*`
- **Tests:** PRD 10 AC-7 and AC-8.
- **Done when:** Costs per day, model, provider and project are queryable.

### USG-6 · Cost on screen

- **Issue:** [#75](https://github.com/atlowChemi/nakama/issues/75)
- **Kind:** task
- **Stage:** M4
- **Blocked by:** USG-5, USG-4, CNV-4
- **Build:** The API-equivalent cost section (period switch, totals, daily chart by provider, by-model
  table, by-project bars, the estimates note) and session usage in the conversation rail.
- **Touches:** `apps/desktop/src/screens/usage/cost*`, `apps/desktop/src/screens/agents/details*`
- **Tests:** Rendering from fixture ledgers per period; chart text alternative.
- **Done when:** All sub-issues are closed.
- **Sub-issues:**
  - USG-6a · Usage screen cost section ([#76](https://github.com/atlowChemi/nakama/issues/76))
  - USG-6b · Session tokens and cost in the details rail ([#77](https://github.com/atlowChemi/nakama/issues/77))
