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
  derived from current tools, such as "2 running tests"), Idle (count and "7 ended today": every
  session that ended since midnight, including those that have left Home under FR-5), and a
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
  folder in a git repository belongs to the repository's main worktree, so one repository is one
  card: the repository's root, any folder inside it (`~/repos/app/docs/design`), a linked worktree
  (a sibling such as `~/repos/app-feature`, or a Claude Code worktree under
  `<repo>/.claude/worktrees/<name>`), and any folder inside a linked worktree. Rows in a linked
  worktree show its branch (or name, when detached). The backend walks up from the folder to the
  nearest `.git`, as git does, but never to the home directory or above it, never onto another
  volume, and at most 40 folders up; a `.git` that is not a file or a git directory (a FIFO, an
  empty folder) is passed over. It reads the `.git` file without running `git`, on a few threads
  of its own so a slow disk never delays ingest, Home or other folders, and sends the session
  again once it knows.
  Folders are compared with symlinks resolved, so one repository reached through two paths is
  one card. Submodules and bare repositories' worktrees are their own card; a malformed `.git`
  file, or a folder in no repository, falls back to the folder itself. A folder that cannot be
  read right now, or does not exist yet (a volume not mounted), is tried again later.
  - **Deleted folders.** Each folder's answer that places it in a repository is saved (in
    `folders.db`, next to the session database), with the worktree's name and branch, so a
    worktree deleted after its session keeps the session on its repository's card, and its rows
    their label, across restarts. A definite, different answer from the disk replaces the saved
    one, and a folder found in no repository has its saved answer dropped. After a repository
    moves, a saved answer for a folder deleted before the move still names the old location.
    With nothing saved, a deleted folder under `<repo>/.claude/worktrees/<name>` still belongs to
    `<repo>`, when `<repo>` is a repository (or deleted too) below the home directory; a folder
    that exists is always placed by the disk.
  - **Sessions outside any repository.** When a session's project folder is in no repository
    (Desktop's per-session folder, the home folder, `~/notes`), the first folder of its current
    run that is in a repository takes its place, whatever started the session (Claude Desktop, a
    terminal, another session's shell; spec question Q83). The run's folders are its `cwd`s and
    the absolute folders its tool calls name (the folder of a file it reads or edits, a folder it
    searches, a folder a Bash command `cd`s into), since the newest session start, in the order
    the run first worked in them. While an older folder of the run has not been looked at
    yet, the session waits on its own folder's card, so which repository it joins never depends on
    which folder resolved first. A folder that cannot be read is passed over, and so is one not
    looked at within 10 seconds (a stuck mount). Once a session is on a repository's card it stays
    there, whatever events arrive or folders resolve later (even if that folder later turns out to
    be a plain folder or is deleted), until a resume (a session start newer than anything Nakama
    had seen of it) changes its project folder; the resumed run is then placed by its own folders
    only. Where each session was placed is saved (in `folders.db`), so a restart puts it on the
    same card. A session that never works in a repository (a terminal session in `~/notes` that
    only reads and edits notes) stays on its project folder's card; one that reads a file in a
    repository, even in passing, joins that repository. Claude's own folders (`~/.claude` or
    `CLAUDE_CONFIG_DIR`, and Claude Desktop's support folder) and ignored folders never place a
    session.
    A session started from another one shows "Started from …" when the two end up on different
    cards.
  - **Order.** Cards are ordered by name, then path, and status never moves them.
  - **Ended sessions.** Home is for what is happening now: a session leaves Home one hour after it
    ended (when it became Ended), whether its row is top-level or nested under a parent, and a
    project card leaves with its last session. A session whose parent has left still names it
    ("Started from …"). Sessions leave live as the hour passes, without a reload. So that rows do
    not move under the user (FR-8), they wait while the pointer or keyboard focus is in Projects,
    the window is in front, and the pointer moved or focus changed in the last 45 seconds; they
    never wait more than 45 seconds past their hour. The store and the Agents list (PRD 08) keep
    every session.
  - **Rows.** Each row: status pill, title (FR-5d), meta (launching app and current tool or last
    event, such as "Terminal · Edit · src/state.rs"), and time in status. Rows open the conversation.
- **FR-5a Unread.** Unread sessions are marked in Projects, sort before other idle sessions, and the
  Idle card's figure counts them with the other idle sessions while its sub-line says how many are
  unread ("2 unread · 7 ended today", as approved on the SHL-D2 board). An Unread row offers Mark as
  read in place of its time while hovered or focused. Rows show the tool when it is not Claude Code
  (PRD 03, FR-18a and FR-18b).
- **FR-5b Pinned projects.** A project card can be pinned. Pinned projects come first, in the order
  they were pinned, then the rest alphabetically. Pins persist across restarts.
- **FR-5c Started sessions.** A session started from another one (PRD 03 FR-13b) is nested under
  its parent's row when both are in the same card: indented, inside the parent's list item, and
  labelled for screen readers ("Started from <parent title>"). When the parent is in another
  card, the row shows a small "Started from <parent title>" line instead; a parent Nakama does not
  know is not named. Rows and nested rows are ordered by their most urgent session, so a child
  that needs you never sinks under an ended parent. A row shows its live nested rows and the
  three most recent ended ones, and says how many more ended ("12 more ended"), counting only
  ended sessions still on Home (FR-5). Sessions forked from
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
