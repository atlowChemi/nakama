# Plan 03: Session ingest and status

PRD: [03 Session ingest and status](../prd/03-session-ingest-and-status.md)\
Milestone: [03 Session ingest and status](https://github.com/atlowChemi/nakama/milestone/3)

### ING-1 · Status reducer

- **Issue:** [#11](https://github.com/atlowChemi/nakama/issues/11)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** SCH-1
- **Build:** A pure reducer in `nakama-core` from (session state, event) to session state: status
  transitions, session creation from any event, attention records, the Desktop-question rule, the
  error marker for failed turns, and the ordering rules from spec question Q3 (microsecond
  timestamps, hook precedence on ties, "older" judged per kind of state). Since then also sticky
  host session ids, Desktop titles and the parent link fact (PRD 03 FR-13b).
- **Touches:** `crates/nakama-core/src/reducer*`
- **Tests:** Table-driven tests for every transition in PRD 03 FR-8 to FR-13; property test that
  applying events in order then replaying gives the same state.
- **Done when:** PRD 03 AC-2 passes.

### ING-2 · SQLite store

- **Issue:** [#12](https://github.com/atlowChemi/nakama/issues/12)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** ING-1
- **Build:** rusqlite with migrations; append-only `events` with unique event ids; `sessions` with
  current state; a store API that appends, deduplicates, applies the reducer and saves in one
  transaction; replay from events. Since then also the host session index (`session_hosts`,
  `session_children`) that links a started session to its parent in either arrival order, in the
  same transaction and in replay (PRD 03 FR-13b).
- **Touches:** `crates/nakama-core/src/store*`
- **Tests:** Duplicate id stored and applied once; replay of a fixture reproduces `sessions` exactly;
  migrations run on an empty and on a previous-version database.
- **Done when:** PRD 03 AC-3 and AC-4 pass.

### ING-3 · Socket server

- **Issue:** [#13](https://github.com/atlowChemi/nakama/issues/13)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** ING-2, SCH-2
- **Build:** tokio Unix listener at `~/.nakama/nakama.sock` (0700 directory, 0600 socket; the
  database stays in Application Support, per Q6), stale socket
  cleanup, single-instance check, concurrent connections, per-line size cap, validation, store, and
  structured logging of rejects. Runs inside the Tauri app process.
- **Touches:** `crates/nakama-core/src/ingest*`, `apps/desktop/src-tauri/src/**`
- **Tests:** Permission bits; second instance exits; a line over the 16 MiB cap (Q30) is dropped and
  logged, and the next line and the next connection still work; 10 concurrent producers at 1,000
  events per second lose nothing.
- **Done when:** PRD 03 AC-1, AC-7 and AC-8 pass.

### ING-4 · UI bridge

- **Issue:** [#14](https://github.com/atlowChemi/nakama/issues/14)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** ING-3, SCH-3
- **Build:** Typed commands `list_sessions` and `get_session`, and a typed `sessions_changed` event,
  coalesced to a few per second. Summaries carry the resolved title and the parent session; a
  link that arrives without a new event of the child's is sent like any change.
- **Touches:** `apps/desktop/src-tauri/src/**`, generated bindings
- **Tests:** A burst of 500 events produces at most a handful of UI events, and the final state is
  correct.
- **Done when:** The UI can list sessions and receive changes through generated bindings.

### ING-P1 · Probe: session end and liveness in Desktop

- **Issue:** [#15](https://github.com/atlowChemi/nakama/issues/15)
- **Kind:** probe
- **Stage:** M2
- **Blocked by:** none
- **Build:** In Claude Desktop, open and close Code sessions and quit Desktop; log whether `SessionEnd`
  fires, and whether a kqueue `NOTE_EXIT` registration on the hook's parent PID fires under Desktop's
  `disclaimer` wrapper. Repeat for a terminal session killed with Ctrl+C and with the terminal closed.
- **Touches:** `docs/probes/ING-P1-desktop-liveness.md`, `docs/probes/scripts/`
- **Tests:** Recorded logs for each case.
- **Done when:** The write-up says which signals ING-5 can rely on for each launcher.

### ING-5 · Liveness with kqueue and startup reconciliation

- **Issue:** [#16](https://github.com/atlowChemi/nakama/issues/16)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-3, ING-P1
- **Build:** Register `NOTE_EXIT` for each new PID; emit a synthetic `session.ended` on exit; record
  the process start time with the PID; on startup, end sessions whose PID is gone or reused. From
  [ING-P1](../probes/ING-P1-desktop-liveness.md): `SessionEnd` fired for every end in Desktop
  (archive, `/clear`, ⌘Q) and the terminal (Ctrl+C, closed tab), and `NOTE_EXIT` on the hook's
  parent PID (`CLAUDE_PID`, the Claude Code process, never `disclaimer` or the shell) fired 0.3 to
  2.4 s after it, so the exit is the backstop. Register per process, not per session: in the
  terminal one process hosts consecutive sessions (`/clear`), and its exit ends every session still
  open on it; a Desktop session resumed after a relaunch has a new PID, so each `session.started`
  registers its PID again. Desktop's Stop button and Esc end nothing.
- **Touches:** `crates/nakama-core/src/liveness*`
- **Tests:** Spawn and kill a child process: Ended within 1 second; restart with a recorded PID that
  now has a different start time: Ended; two sessions on one PID (a `/clear`) both end on its exit;
  a resumed session with a new PID ends on the new PID's exit, not the old one's.
- **Done when:** PRD 03 AC-5 and AC-6 pass.

### ING-6 · Staleness and retention

- **Issue:** [#17](https://github.com/atlowChemi/nakama/issues/17)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-2
- **Build:** Stale marking for sessions with no PID and no events for a configurable period; retention
  jobs for events (7 days by age) and ended sessions (7 days after ending), both configurable.
  After each retention pass, run `PRAGMA incremental_vacuum` (the store creates the database with
  `auto_vacuum = INCREMENTAL`), so the file shrinks. Per Q32, the `sessions` row becomes the source
  of truth: add plain columns for facts set once (title, working directory, start time, transcript
  path), make the store's rebuild replay the kept events on top of them, and update the store's
  docs, which today call the events the source of truth.
- **Touches:** `crates/nakama-core/src/retention*`
- **Tests:** Fake-clock tests for each rule; a session whose oldest events were deleted keeps its
  facts and, if active within the window, its status after a rebuild.
- **Done when:** Rules run on a schedule and on startup, and tests pass.

### ING-7 · Launcher resolution and ignore list

- **Issue:** [#18](https://github.com/atlowChemi/nakama/issues/18)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-3
- **Build:** Resolve the launching app by walking the agent process's ancestry (libproc) to the
  nearest app bundle or known terminal; store it with the session. Apply an ignore list (working
  directory prefix or launcher) to session lists and notifications.
- **Touches:** `crates/nakama-core/src/launcher*`, `crates/nakama-core/src/ignore*`, the store's
  intake (`store/intake*`), the UI bridge (`sessions/`) and typed commands for the list (Settings
  comes in INS-7b). Ignored sessions' events are not stored (spec question Q47); see
  [the ignore list](../ignore-list.md).
- **Tests:** Ancestry fixtures map to Claude Desktop, Terminal, an IDE and another launcher; ignored
  sessions are excluded from lists and notifications.
- **Done when:** PRD 03 AC-9 and AC-10 pass.

### ING-8 · Tool and unread state

- **Issue:** [#134](https://github.com/atlowChemi/nakama/issues/134)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-2, HKH-5
- **Build:** Store the reporting tool per session; track when each session's last assistant message
  arrived and when you last saw it; derive Unread (PRD 03, FR-18b); commands to mark seen and mark
  read; clear on the next `turn.started`.
- **Touches:** `crates/nakama-core/src/reducer*`, `crates/nakama-core/src/store*`, typed commands
- **Tests:** Unread after a finished turn with a message; cleared by opening, by a new prompt and by
  mark read; never set while Needs you; never counted in the badge.
- **Done when:** Sessions expose tool and unread state to the UI.
