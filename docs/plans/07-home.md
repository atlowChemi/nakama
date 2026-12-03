# Plan 07: Home

PRD: [07 Home](../prd/07-home.md)\
Milestone: [07 Home](https://github.com/atlowChemi/nakama/milestone/7)

### HOM-1 · Live projects list

- **Issue:** [#46](https://github.com/atlowChemi/nakama/issues/46)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** ING-4, SHL-1
- **Build:** The Home screen's Projects section: sessions grouped by project folder (every folder
  in a git repository, linked worktrees and folders inside them included, under the repository's
  main worktree, also once a worktree is deleted; rows labelled with the worktree's branch; a
  session's project folder in no repository gives way, once and for good, to the first repository
  its current run works in, by its `cwd`s and the folders its tool calls name, spec question Q83), each project with name, path and status summary,
  each row with status pill, title, meta (the current tool, or the last event's kind when none
  runs, and the end reason on an Ended row) and time in status, updating live from
  `sessions_changed`. Sessions started from another one nest under it in the same card, or name it
  ("Started from …") from another card (PRD 07 FR-5c); titles fall back from the custom title to
  Desktop's to the latest prompt (FR-5d). The launcher in the meta line arrives with ING-7 and the
  Unread state with HOM-5 (both M2).
- **Touches:** `apps/desktop/src/screens/home/**`
- **Tests:** Grouping and summary from a fixture; a status change event updates the row without
  reload. Repository resolution on temporary folder layouts: subfolders of a main checkout and of
  sibling and Claude Code worktrees, a deleted worktree (by its path, and by its saved answer
  across a reopen), the walk-up bounds, a FIFO `.git`, and a project folder outside any
  repository: a Desktop session joining the first repository worked in and never changing card
  after, in every arrival order; a resume placed by its own run; a terminal session never moving.
- **Done when:** A Claude Code session's status changes appear on Home within 1 second (the M1 demo).

### HOM-2 · Header and summary counts

- **Issue:** [#47](https://github.com/atlowChemi/nakama/issues/47)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HOM-1
- **Build:** Header line and search field (opens ⌘K once SHL-6 lands); the Needs you, Working and Idle
  count cards with longest wait, working sub-line and ended today; the usage card slot (hidden).
- **Touches:** `apps/desktop/src/screens/home/**`
- **Tests:** Counts and sub-lines from fixtures.
- **Done when:** PRD 07 AC-1 passes.

### HOM-3 · Needs you cards

- **Issue:** [#48](https://github.com/atlowChemi/nakama/issues/48)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HOM-1, HKH-3
- **Build:** Cards oldest first, permission and question variants as designed, Open conversation link;
  action buttons visible but disabled with an explanation until PRD 09.
- **Touches:** `apps/desktop/src/screens/home/needs*`
- **Tests:** Ordering and fields per variant; a card appears and leaves as attention starts and
  resolves.
- **Done when:** PRD 07 AC-2 passes.

### HOM-4 · Empty states and narrow layout

- **Issue:** [#49](https://github.com/atlowChemi/nakama/issues/49)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HOM-2
- **Build:** Empty states (nothing connected, no sessions, nothing needs you, no projects), later
  sections absent until their data exists, and wrapping grids at narrow widths.
- **Touches:** `apps/desktop/src/screens/home/**`
- **Tests:** Each empty state per condition; axe in both themes; no horizontal scroll at 640 px.
- **Done when:** PRD 07 AC-4 to AC-6 pass.

### HOM-5 · Unread and tool labels on Home

- **Issue:** [#136](https://github.com/atlowChemi/nakama/issues/136)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-8, HOM-2, SHL-D2
- **Build:** Unread marking and ordering in Projects, the unread count on the Idle card, and tool
  labels on rows, as designed in SHL-D2.
- **Touches:** `apps/desktop/src/screens/home/**`, `apps/desktop/src/components/status/**`
- **Tests:** Fixtures with unread and non-Claude sessions render as designed; ordering; the Idle card
  count.
- **Done when:** PRD 07 FR-5a is met.

### HOM-6 · Pinned projects

- **Issue:** [#170](https://github.com/atlowChemi/nakama/issues/170)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HOM-1
- **Build:** Pin and unpin a project card on Home. Pinned projects come first, in the order they were
  pinned; the rest follow alphabetically (name, then path, as `compareProjects` sorts them today).
  A pin is keyed by the project folder, persists in the session database, and keeps an ended-only
  project's card on Home after its sessions have left it (HOM-7). Status never moves a card (PRD 07 FR-8).
  Known limit: a pin names the card's id when it was pinned. If that folder later belongs to
  another card (a Claude Desktop session joining a repository's card, a plain folder that becomes
  a git repository), the pin stays as an empty card, which the user unpins; pins are not moved
  or pruned on their own, since a folder that has not resolved yet looks the same.
- **Touches:** `apps/desktop/src/screens/home/**`, `apps/desktop/src-tauri/src/**`,
  `crates/nakama-core/src/store/**`
- **Tests:** Pinned first in pin order, the rest alphabetical; unpinning returns a card to its
  alphabetical place; pins survive a store reopen; a pinned project stays after its sessions left;
  the pin control is keyboard-reachable and labelled.
- **Done when:** PRD 07 FR-5b is met.

### HOM-7 · Ended sessions leave Home after 1 hour

- **Issue:** [#176](https://github.com/atlowChemi/nakama/issues/176)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HOM-1
- **Build:** A session leaves Home one hour after it ended (`ENDED_ON_HOME_US`), top-level or nested,
  and a project card leaves with its last session, replacing the 24-hour project TTL. "N more ended"
  counts only ended sessions still on Home. Removal is live on the clock and waits, at most 45
  seconds, while the pointer or focus is in Projects (PRD 07 FR-8). The Idle card's "ended today"
  still counts the whole day.
- **Touches:** `apps/desktop/src/screens/home/**`, `docs/prd/07-home.md`, `docs/plans/07-home.md`
- **Tests:** Ended 59 minutes ago is shown and 61 minutes ago is not; the boundary passes live as the
  clock ticks; a project with only expired sessions is gone and a live session keeps its card; nested
  ended children follow the rule; "N more ended" excludes expired sessions.
- **Done when:** Home never shows a session that ended more than an hour and 45 seconds ago.
