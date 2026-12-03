# Plan 14: Workstreams and Summary

PRD: [14 Workstreams and Summary](../prd/14-workstreams-and-summary.md)\
Milestone: [14 Workstreams and Summary](https://github.com/atlowChemi/nakama/milestone/14)

### SUM-1 · Workstream model and provenance

- **Issue:** [#95](https://github.com/atlowChemi/nakama/issues/95)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** ING-2
- **Build:** `workstreams`, `phases` and `links` tables; every fact with its source; precedence and
  confirm and dismiss rules as pure functions. `links` are typed per PRD 14 FR-4a, so a workstream
  is a container that V2 can turn into a task without a migration (pending Q65, Q69, Q70).
- **Touches:** `crates/nakama-core/src/workstreams/**`
- **Tests:** PRD 14 AC-1.
- **Done when:** Facts from any source merge with the right precedence.

### SUM-2 · Synced workstreams and branch linking

- **Issue:** [#96](https://github.com/atlowChemi/nakama/issues/96)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SUM-1, SYN-1, SYN-2, SYN-3
- **Build:** Workstreams from Linear tickets and GitHub milestones; PRs linked to phases; sessions
  linked by ticket ids in branch names, using the Linear team keys.
- **Touches:** `crates/nakama-core/src/workstreams/link*`
- **Tests:** PRD 14 AC-2.
- **Done when:** Synced workstreams with linked sessions exist without any model call.

### SUM-3 · Agent reports and the SessionStart reminder

- **Issue:** [#97](https://github.com/atlowChemi/nakama/issues/97)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SUM-1, MCP-2
- **Build:** Handle `workstream_report` as Agent facts; the one-line `SessionStart` context output when
  the MCP integration is connected.
- **Touches:** `crates/nakama-core/src/workstreams/report*`, `crates/nakama-helper/src/hook/**`
- **Tests:** PRD 14 AC-4 and AC-5.
- **Done when:** Sessions can report their workstream and are reminded that they can.

### SUM-4 · Phase status and next step

- **Issue:** [#98](https://github.com/atlowChemi/nakama/issues/98)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SUM-2
- **Build:** Phase status derivation, progress text and next-step rules (PRD 14 FR-10 and FR-11).
- **Touches:** `crates/nakama-core/src/workstreams/derive*`
- **Tests:** PRD 14 AC-3.
- **Done when:** Every workstream has derived phase states, progress and a next step.

### SUM-5 · Summary screen

- **Issue:** [#99](https://github.com/atlowChemi/nakama/issues/99)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SUM-4, SHL-2
- **Build:** The Summary screen as designed, without the aggregator parts (added by AGG-4).
- **Touches:** `apps/desktop/src/screens/summary/**`
- **Tests:** Component tests per sub-issue; PRD 14 AC-6 and AC-7; axe in both themes.
- **Done when:** All sub-issues are closed.
- **Sub-issues:**
  - SUM-5a · Workstream cards with phase track and phase table ([#100](https://github.com/atlowChemi/nakama/issues/100))
  - SUM-5b · Repo filter ([#101](https://github.com/atlowChemi/nakama/issues/101))
  - SUM-5c · Not linked list and the Link action ([#102](https://github.com/atlowChemi/nakama/issues/102))
  - SUM-5d · Sources legend and italic inferred rendering ([#103](https://github.com/atlowChemi/nakama/issues/103))

### SUM-6 · Home summary strip

- **Issue:** [#104](https://github.com/atlowChemi/nakama/issues/104)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SUM-4, HOM-2
- **Build:** One compact card per active workstream on Home with phase track, counts, next step and
  Open summary.
- **Touches:** `apps/desktop/src/screens/home/summary*`
- **Tests:** Rendering from fixtures; amber next step when it waits on you.
- **Done when:** Home shows the strip when workstreams exist.

### SUM-D1 · Design: confirm and dismiss inferred facts

- **Issue:** [#105](https://github.com/atlowChemi/nakama/issues/105)
- **Kind:** design
- **Stage:** M9
- **Blocked by:** none
- **Build:** Add to the Summary board, in dark and light: how an inferred phase, link or note is
  confirmed or dismissed.
- **Touches:** The design canvas
- **Tests:** None (design).
- **Done when:** The maintainer approves the design.
