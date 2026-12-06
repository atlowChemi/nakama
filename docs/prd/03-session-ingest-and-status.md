# PRD 03: Session ingest and status

## Goal

The backend receives every producer's messages over one user-only Unix socket, validates and stores
them, and keeps an accurate status for every session: Working, Needs you, Idle or Ended. Status
changes reach the UI within a second, and sessions whose process is gone become Ended immediately,
without polling.

## User stories

- As a developer, I see a session appear in Nakama as soon as it reports anything, even if it was
  already running when I connected Nakama.
- As a developer, I trust that Needs you means a session is blocked on me, and that a session I
  closed shows as Ended.
- As a developer, I know nobody but my user can send events to Nakama or read its data.
- As a developer, I can hide sessions from tool-internal agents I never want to see.

## Functional requirements

### Socket server

- **FR-1** The backend listens on a Unix domain socket at `~/.nakama/nakama.sock`, a short path well
  under macOS's 104-byte limit (spec question Q6). The directory is mode 0700 and the socket 0600. No
  TCP listener exists.
- **FR-2** On start, a stale socket file from a crashed run is removed; if another Nakama instance is
  already listening, the second instance exits (single instance).
- **FR-3** Connections are handled concurrently. Each line is size-capped before parsing; oversized
  or malformed input is rejected, logged with the producer's source, and does not affect other
  connections.
- **FR-4** Every message is validated with the generated JSON Schema before deserializing (PRD 02).

### Storage

- **FR-4a** The database and logs live in `~/Library/Application Support/dev.atlow.nakama/` (Q6).
- **FR-5** SQLite holds an append-only `events` table and a `sessions` table with each session's
  current reducer state. Events with an id already stored are ignored (deduplication). The
  `sessions` row is the source of truth; events are a recent log (Q32).
- **FR-6** Session state can be rebuilt by replaying the kept events through the reducer, on top of
  the session's stored facts (title, working directory, project folder, host session, parent,
  start time, transcript path). For every
  session whose events are all kept, the result equals the stored state (Q32).
- **FR-7** Retention: events 7 days by age, ended sessions 7 days after ending (both configurable,
  Q32).

### Status

- **FR-8** Status is a pure reducer over events, with no clock and no I/O. Transitions follow the
  spec's status machine:
  - Idle to Working on a prompt or a tool call; Working to Idle on turn finished or failed.
  - Working to Needs you on a permission or question; Needs you to Working when answered or resumed.
  - Any state to Ended on session end or process exit. Ended has no way out except a newer
    `session.started` (a resumed session), which makes the session Idle, or a newer event from
    another process than the one the end ended (a resume whose `session.started` Nakama never
    got, Q89); other events after the end do not reopen it. The other exception is a stale end
    (FR-16): any event newer than it revives the session (Q49).
- **FR-9** A session is created from whatever event arrives first, not only `session.started`.
- **FR-10** A `turn.finished` after a Desktop question (PRD 04, FR-8) maps to Needs you (question)
  with its options, not Idle.
- **FR-11** `turn.failed` maps to Idle with an error marker shown in the UI.
- **FR-12** Events older than the last applied event for that session are ignored, by these rules
  (spec question Q3): microsecond timestamps from the producer; ties broken by hook precedence (for
  example `tool.finished` before `turn.finished`); and "older" judged per kind of state, so a late
  `tool.finished` cannot undo a newer `turn.finished`, while a late `attention.requested` for the same
  tool call still applies.
- **FR-13** Attention records why a session needs you (permission with tool and summary, or question
  with options) and since when.
- **FR-13a** The project folder and the working directory the session started in are sticky facts:
  each keeps the value from the newest `session.started` that carried one, else the oldest event
  that did. Later events of the same process never move them, whatever order they arrive in, so a
  session that runs `cd` stays in one project. A session resumed from another folder
  (`claude --resume <id>` works from any folder) moves with its new process. The host session id
  (Claude Desktop's `local_<uuid>`) is sticky the same way.
- **FR-13b Parent and title.** A session started from another one is linked to it through host
  session ids: the parent's starting call names the child's host session id (PRD 04 FR-9a), and
  the child's events carry it. The backend keeps an index from host session id to the sessions
  that carried it and to the sessions whose call started it, updated from both sides, and links
  the two as soon as it holds both halves, whichever arrives first, including a child that was
  already running when Nakama was connected. The link is saved with the event that completes it
  and rebuilt by replay; the newest starting call wins, and a session is never its own parent.
  Processes a session starts from its shell inherit its host session id, so only the host
  session's own sessions are linked: its owner, the session that reported the id first over all
  history (it stays the owner after it moves to another host session, so a nested session is
  never promoted), and the sessions Desktop started there under a new session id
  (`session.started` source `clear` or `resume`, such as after Desktop restarts). Any other
  session reporting the id (`startup`, `compact`, or a start never seen) is nested: its host
  session id and host title are ignored, and its producer's `parent_session` stands. A session
  resumed under another host id belongs to that one from then on. The backend
  recomputes every session of a host session whenever one of these inputs changes, so the result
  does not depend on arrival order. A session's title is its custom title (Claude Code's
  `session_title`), else its host title (Claude Desktop's, unless it is nested), else the title
  its starting call gave it.

### Liveness and staleness

- **FR-14** On the first event carrying a PID, the backend registers a kqueue process-exit
  notification for it. When the process exits, the backend emits a synthetic `session.ended`
  (reason `process_exited`) for each session still open on that process, dated just after the
  session's newest event, and naming the process that exited (its `pid`). It is a hard end, like a
  hook's (FR-8): a newer `session.started`, such as a resume on a new PID, or any newer event of
  another process (Q89), revives the session, and a hook's `SessionEnd` that arrives later keeps
  its own reason. Only Claude Code sessions are watched: only their PID is known to be the agent
  itself (ING-P1).
- **FR-15** To protect against PID reuse across Nakama restarts, the backend records the process
  start time with the PID and, on startup, ends sessions whose PID is gone or now belongs to a
  different process.
- **FR-16** Sessions that liveness does not watch (no PID, another agent's PID, or a process it
  could not watch) and with no events for a configurable period (default 1 day) are marked
  Ended as stale, with a synthetic `session.ended` whose reason is `stale`. A stale end is soft:
  any newer event revives the session, since a session nothing can watch may only have been quiet
  (Q49).

### Launcher and ignore list

- **FR-17** The backend resolves the launching app (Claude Desktop, a terminal app, an IDE, or
  another launcher) by walking the agent process's ancestry, and stores it with the session.
- **FR-18** An ignore list (by working directory prefix or launcher) hides matching sessions from
  every view and from notifications. It is edited in Settings (PRD 05).

### Tool and unread state

- **FR-18a Tool.** Each session records the tool that reports it (Claude Code, a Claude Code
  background job, or another agent that imports Claude Code hooks, by name), shown wherever the
  session appears (spec question Q28).
- **FR-18b Unread** (spec question Q29). A session that is not waiting on you, but whose agent posted
  a message you have not seen, is **Unread**: its turn finished with a message after the time you
  last saw the session. It is a presentation state layered on Idle, so the four-state status machine
  is unchanged. It clears when you open the session's conversation in Nakama, when you send the
  session a new prompt (from anywhere, through `UserPromptSubmit`), or when you mark it read. Nakama
  cannot tell when you read the reply in the session's own window without answering, so marking read
  by hand is always available. Unread never drives the menu bar badge, which stays Needs you only.

### UI bridge

- **FR-19** Typed Tauri commands list sessions and get one session; a typed event notifies the UI of
  changed sessions. Notifications are coalesced so a burst of tool events causes at most a few UI
  updates per second.

## Acceptance criteria

- **AC-1** The socket file is mode 0600 inside a 0700 directory; a test connecting as the same user
  succeeds, and the socket path is the only listening endpoint (no TCP port open).
- **AC-2** Reducer tests cover every transition in FR-8 plus FR-9 to FR-12, including: first event is
  `tool.started` creates a Working session; out-of-order event ignored; `turn.finished` after a
  Desktop question is Needs you.
- **AC-3** Replaying the stored events of a fixture day reproduces the stored `sessions` table
  exactly.
- **AC-4** A duplicate event id is stored once and applied once.
- **AC-5** Killing a registered process makes its session Ended within 1 second, with no polling
  loop in the code path.
- **AC-6** After restarting Nakama with a recorded PID that now belongs to another process, that
  session is Ended.
- **AC-7** A line over the 16 MiB line cap (Q30) is dropped without parsing and logged, and the next
  valid batch on the same connection and on a new connection succeed. A smaller line, such as 2 MB,
  is accepted.
- **AC-8** 1,000 events per second from 10 concurrent producers are stored and applied without loss,
  with UI notifications capped as in FR-19.
- **AC-9** A session whose working directory matches the ignore list never appears in session lists
  or triggers a notification.
- **AC-10** Sessions launched from Claude Desktop, Terminal and one other launcher show the right
  launching app.
- **AC-11** A child session is linked to its parent whether the child's events or the parent's
  starting call arrive first, and the link survives a restart and a rebuild from events. A
  nested session that inherited the host session id and started with `startup` is not linked,
  and every arrival order of the same events gives the same links. Known limits (spec, "Hook data
  only"): a nested session whose first event is seen before any of its host session's owner
  (Nakama connected while both ran) is taken for the owner until an older event of the owner
  arrives, and a `claude -p --resume` run from a session's shell passes for a successor. The
  title follows FR-13b's order.

## Out of scope

- Producing events (PRD 04 and others).
- Screens (PRDs 06 to 08). This PRD exposes data and events only.
- Workstreams and usage tables (PRDs 10 and 14).

## Dependencies

- PRD 01 (workspace), PRD 02 (types, validation, framing).

## Untested assumptions it depends on

- **Session end and liveness in Desktop:** does closing a Desktop session fire `SessionEnd`, and does
  kqueue see the Claude Code process exit under Desktop's `disclaimer` wrapper?

## Open questions

- Q5 (events lost while Nakama is not running).
