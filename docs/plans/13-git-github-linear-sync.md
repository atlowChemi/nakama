# Plan 13: Git, GitHub and Linear sync

PRD: [13 Git, GitHub and Linear sync](../prd/13-git-github-linear-sync.md)\
Milestone: [13 Git, GitHub and Linear sync](https://github.com/atlowChemi/nakama/milestone/13)

### SYN-P1 · Probe: sync sources

- **Issue:** [#89](https://github.com/atlowChemi/nakama/issues/89)
- **Kind:** probe
- **Stage:** M8
- **Blocked by:** none
- **Build:** On the owner's machine: list the owner's PRs, CI states, reviews and approvals with `gh`
  (both `gh api` subprocess calls and a token-based HTTP client), measuring calls and rate-limit cost
  for one sync; read commits and `Co-Authored-By` trailers from several repos; query Linear for
  assigned issues and their descriptions.
- **Touches:** `docs/probes/SYN-P1-sync.md`, sanitized fixtures
- **Tests:** Recorded query shapes, counts and costs.
- **Done when:** The write-up feeds SYN-D1 and lists the identities and agent co-author names seen.

### SYN-D1 · Decision: GitHub access and git reading

- **Issue:** [#90](https://github.com/atlowChemi/nakama/issues/90)
- **Kind:** decision
- **Stage:** M8
- **Blocked by:** SYN-P1
- **Build:** ADR choosing between `gh api` subprocesses and a token-based HTTP client, and between a
  git library and the `git` CLI (PRD 13 open options).
- **Touches:** `docs/adr/0003-sync-access.md`
- **Tests:** None (decision record).
- **Done when:** The maintainer has approved the ADR.

### SYN-1 · Repositories and local git

- **Issue:** [#91](https://github.com/atlowChemi/nakama/issues/91)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SYN-D1, ING-2
- **Build:** Repo discovery from session working directories plus Settings; identities from git
  config and Settings; commits per repo and day; trailer parsing with agent and pairing
  classification; facts stored with source Git.
- **Touches:** `crates/nakama-core/src/sync/git*`
- **Tests:** PRD 13 AC-1 and AC-2.
- **Done when:** Commits and co-authors for all discovered repos are stored and refreshed.

### SYN-2 · GitHub sync

- **Issue:** [#92](https://github.com/atlowChemi/nakama/issues/92)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SYN-D1, ING-2
- **Build:** Your PRs, CI status, reviews and approvals in both directions, through `gh`
  authentication; polling at most every few minutes with backoff and rate-limit handling; manual
  refresh. Also the relations of PRD 13 FR-13 that GitHub provides: the issues each pull request
  closes or references, and sub-issue and blocking links of those issues where the same query
  returns them.
- **Touches:** `crates/nakama-core/src/sync/github*`
- **Tests:** PRD 13 AC-3 and AC-7 against recorded responses.
- **Done when:** GitHub facts are stored and refreshed.

### SYN-3 · Linear key and sync

- **Issue:** [#93](https://github.com/atlowChemi/nakama/issues/93)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SYN-P1, INS-7
- **Build:** Settings entry for the Linear API key stored in the Keychain; assigned issues with state,
  team and description phases (format per Q22); polling with backoff. Also the tickets' relations
  (PRD 13 FR-13): parent and sub-issue, blocks and blocked by, related and duplicate.
- **Touches:** `crates/nakama-core/src/sync/linear*`, `apps/desktop/src/screens/settings/linear*`
- **Tests:** PRD 13 AC-4 and AC-7; phase parsing tests.
- **Done when:** Linear tickets are stored and refreshed.

### SYN-4 · Sync status and egress check

- **Issue:** [#94](https://github.com/atlowChemi/nakama/issues/94)
- **Kind:** task
- **Stage:** M8
- **Blocked by:** SYN-2, SYN-3
- **Build:** Last success and error per source in Settings and next to dependent numbers; offline
  behaviour; a test that sync connects only to GitHub and Linear API hosts.
- **Touches:** `crates/nakama-core/src/sync/**`, Settings
- **Tests:** PRD 13 AC-5 and AC-6.
- **Done when:** Sync health is visible and egress is verified.
