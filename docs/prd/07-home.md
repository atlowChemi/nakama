# PRD 07: Home

## Goal

Home answers "what needs me right now?" at a glance: counts by status, the sessions blocked on you
(answerable in place), every live session grouped by project, and, as later PRDs land, usage,
workstreams and agent panels.

## User stories

- As a developer, I see how many sessions need me, how long the oldest has waited, and how many are
  working or idle.
- As a developer, I see each blocked session's ask and answer it without opening the conversation.
- As a developer, I see all my sessions grouped by project, with what each is doing right now.
- As a developer, Home updates live while I watch it.

## Functional requirements

- **FR-1 Header.** Title, a one-line summary ("3 sessions need you · 3 working · 3 idle, across 4
  projects") and a search field that opens the ⌘K palette (PRD 06).
- **FR-2 Summary counts.** Needs you (count and longest wait), Working (count and a short sub-line
  derived from current tools, such as "2 running tests"), Idle (count and "7 ended today"), and a
  usage card with the current windows per provider (PRD 10; hidden until then).
- **FR-3 Needs you cards,** oldest first. Each shows the kind (Permission or Question) and wait time,
  project, launching app, session title, and:
  - Permission: "Wants to run <tool>" and the one-line summary (for example the Bash command) in a
    code block, with Allow once and Deny.
  - Question: the ask, and the agent's own options as buttons.
  - An "Open conversation" link.
    Action buttons are visible but disabled, with an explanation, until PRD 09 enables them.
- **FR-4 Summary strip.** One compact card per active workstream (phase track, counts per phase
  status, next step, amber when it waits on you), with an "Open summary" link. Provided by PRD 14;
  hidden until then.
- **FR-5 Projects.** Sessions grouped by project folder (project name and path) with a status
  summary per project. The project folder is where the session was started (Claude Code's
  `CLAUDE_PROJECT_DIR`), else the working directory it started in; never its current working
  directory, which follows `cd`, so a session stays in one card for its whole life. A project
  folder that is a linked git worktree (a sibling such as `~/repos/app-feature`, or a Claude Code
  worktree under `<repo>/.claude/worktrees/<name>`) belongs to its repository's main worktree, so
  one repository is one card; its rows show the worktree's branch (or name, when detached). The
  backend resolves this from the folder's `.git` file without running `git`, on a few threads of
  its own so a slow disk never delays ingest, Home or other folders, and sends the session again
  once it knows.
  Folders are compared with symlinks resolved, so one repository reached through two paths is
  one card. Submodules, bare repositories and malformed files fall back to the folder itself; a
  folder that cannot be read right now, or does not exist yet (a volume not mounted), is tried
  again later. Cards are ordered by name, then
  path, and status never moves them. Each row: status pill, title (FR-5d), meta
  (launching app and current tool or last event, such as "Terminal · Edit · src/state.rs"), and
  time in status. Rows open the conversation.
- **FR-5a Unread.** Unread sessions are marked in Projects, sort before other idle sessions, and the
  Idle card shows how many are unread ("3 idle · 2 unread"). Rows show the tool when it is not
  Claude Code (PRD 03, FR-18a and FR-18b).
- **FR-5b Pinned projects.** A project card can be pinned. Pinned projects come first, in the order
  they were pinned, then the rest alphabetically. Pins persist across restarts.
- **FR-5c Started sessions.** A session started from another one (PRD 03 FR-13b) is nested under
  its parent's row when both are in the same card: indented, inside the parent's list item, and
  labelled for screen readers ("Started from <parent title>"). When the parent is in another
  card, the row shows a small "Started from <parent title>" line instead; a parent Nakama does not
  know is not named. Rows and nested rows are ordered by their most urgent session, so a child
  that needs you never sinks under an ended parent. A row shows its live nested rows and the
  three most recent ended ones, and says how many more ended ("12 more ended"). Sessions forked from
  Claude Desktop's own interface are not linked (PRD 04 FR-9a) and show as unrelated rows.
- **FR-5d Titles.** A row's title is the session's custom title, else Claude Desktop's title for
  it, else the title its starting session gave it, else its latest prompt, else "Untitled
  session".
- **FR-6 Agent panels.** Live panels, each labelled "drawn by <session> · <age>". Provided by
  PRD 12; hidden until then.
- **FR-7 Empty states.** Nothing connected (points to onboarding), no sessions yet, nothing needs
  you, no projects.
- **FR-8 Live updates.** Changes appear without reload; times tick; a session moving into Needs you
  moves its card into place without the page jumping under the pointer.

## Acceptance criteria

- **AC-1** With fixture sessions in each status, the counts, longest wait and grouping match the
  fixture exactly.
- **AC-2** Needs you cards are ordered oldest first, and permission and question cards show the
  fields in FR-3.
- **AC-3** A status change from the backend is visible on Home within 1 second, without reload.
- **AC-4** Sections owned by later PRDs are absent (not empty boxes) until their data exists.
- **AC-5** Each empty state appears for its condition.
- **AC-6** Home has no accessibility violations (axe) in both themes and works at a narrow window
  width (grids wrap, nothing scrolls sideways).
- **AC-7** A child session in its parent's card is nested under it, and one in another card names
  its parent; titles follow FR-5d.

## Out of scope

- Performing replies (PRD 09); usage data (PRD 10); workstreams (PRD 14); panels (PRD 12).

## Dependencies

- PRD 03 (sessions), PRD 06 (shell, status components). Later, PRDs 09, 10, 12 and 14 fill their
  sections.

## Untested assumptions it depends on

None directly.

## Design references

Design canvas: Home (dark and light).
