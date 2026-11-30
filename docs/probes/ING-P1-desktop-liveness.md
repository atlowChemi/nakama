# ING-P1: session end and liveness in Desktop and the terminal

- **Date and versions:** 2026-11-30. macOS 26.4.1, Claude Desktop 7.37095.0 with its bundled
  Claude Code 2.1.331, a terminal Claude Code (2.1.332 installed the same day) in zsh. Same capture
  as [HKH-P1](HKH-P1-permission-events.md#setup), which describes it; the liveness watcher
  ([`probe-liveness-watch.py`](scripts/probe-liveness-watch.py)) registered kqueue `NOTE_EXIT` on
  every process in each hook's chain and on `CLAUDE_PID`.
- **Issue:** [#15](https://github.com/atlowChemi/nakama/issues/15)
- **Question:** "In Claude Desktop, open and close Code sessions and quit Desktop; log whether
  `SessionEnd` fires, and whether a kqueue `NOTE_EXIT` registration on the hook's parent PID fires
  under Desktop's `disclaimer` wrapper. Repeat for a terminal session killed with Ctrl+C and with the
  terminal closed." Done when "the write-up says which signals ING-5 can rely on for each launcher".

## Setup

| Step | What the owner did                                                                                                | Sessions         |
| ---- | ----------------------------------------------------------------------------------------------------------------- | ---------------- |
| C1   | Two new Desktop sessions: one stopped (its first turn), one archived                                              | S3, S4           |
| C2   | `/clear` in the Part A Desktop session and in the Part A terminal session                                         | S1 → S6, S2 → S5 |
| C3   | Two Desktop sessions: one idle (S3), one running `sleep 60 && touch <file>` in the background (S6); then ⌘Q, 10 s | S3, S6           |
| C4   | Desktop relaunched; "hi again" sent (it reached both C3 sessions)                                                 | S3, S6           |
| C5   | A terminal `claude` ended with Ctrl+C twice; then a new `claude` in the same tab, ended by closing the tab        | S5, S7           |

Fixtures: [`fixtures/ing-p1/`](fixtures/ing-p1/), one per case, with the hooks and the watcher's
`NOTE_EXIT` lines (processes named by role: agent `P<n>`, its `disclaimer`, `Claude.app`, `shell`).

## Observations

**The process chain.** In all 160 records the helper's parent was the Claude Code process itself
(`PPID` equal to `CLAUDE_PID`): `claude ← disclaimer ← Claude` in Desktop (the agent is Desktop's
bundled `claude.app`), `claude ← zsh ← terminal app` in the terminal.

### Desktop

Times in ms from the case's `SessionEnd`.

| Case                           | `SessionEnd` `reason`               | Agent `NOTE_EXIT` | `disclaimer` `NOTE_EXIT` | Then                                                                        |
| ------------------------------ | ----------------------------------- | ----------------- | ------------------------ | --------------------------------------------------------------------------- |
| C1 stop (S3)                   | none                                | none              | none                     | no `Stop` either; the process lives on and takes the next prompt            |
| C1 archive (S4)                | `other`                             | +526              | +529                     |                                                                             |
| C2 `/clear` (S1)               | `other`                             | +475              | +476                     | the next prompt, 58 s later, starts a new process: `SessionStart` `startup` |
| C3 ⌘Q, idle session (S3)       | `other`                             | +391              | +392                     | `Claude.app` exits at +445                                                  |
| C3 ⌘Q, background command (S6) | `other` (after `Claude.app` exited) | +2,358            | +6,112                   | the background command was killed: its file never appeared                  |

- **⌘Q ends every session cleanly.** All 13 Desktop sessions open at the time (the two probe
  sessions and 11 others) fired `SessionEnd` with `reason: "other"` within 0.84 s, and every agent
  process exited within 3.1 s of the first one. Two `SessionEnd` hooks started after `Claude.app`
  had exited (their chain was `claude ← disclaimer`); they ran to completion. A `disclaimer` exits
  with its agent or up to 6.8 s after the first `SessionEnd`.
- **`/clear` in Desktop is not the terminal's `/clear`.** Desktop ends the process (`SessionEnd`
  `other`, exit) and starts a new one only when the next prompt is sent, with
  `SessionStart` `source: "startup"`, a new `session_id` and the same `CLAUDE_CODE_HOST_SESSION_ID`.
- **Relaunch (C4).** Desktop starts no session process at launch. A session's process starts when
  it is opened or sent a prompt: `SessionStart` with `source: "resume"`, the **same `session_id`**
  as before the quit, a new PID, the same host session id, and `session_title`. S6's came 4.1 s
  before its prompt, S3's 0.5 s. One non-probe session also resumed with no prompt at all, so a
  resume does not imply a turn.
- **"Keeps running in the background"** (Desktop's permission card for the C3 command) means within
  the session: the command died with the process at ⌘Q, and no hook reported it. The C4 check for
  its file ran before the 60 s were up, so it proves nothing by itself; the file was still missing
  afterwards.

### Terminal

| Case                  | `SessionEnd` `reason` | Agent `NOTE_EXIT`   | Notes                                                          |
| --------------------- | --------------------- | ------------------- | -------------------------------------------------------------- |
| C2 `/clear` (S2 → S5) | `clear`               | none (same process) | `SessionStart` `source: "clear"` 39 ms later, new `session_id` |
| C5 Ctrl+C twice (S5)  | `prompt_input_exit`   | +357                | the turn interrupted by the first Ctrl+C fired no `Stop`       |
| C5 tab closed (S7)    | `other`               | +325                | the shell exited first, 310 ms before `SessionEnd`             |

### kqueue `NOTE_EXIT`

Registered from outside the process tree (the watcher is no relative of Claude Code), it fired for
every agent that ended, under Desktop's `disclaimer` and in the terminal, including after
`Claude.app` itself had exited. The only watched agents without an exit were the three resumed in C4,
still running when the capture stopped. It always came after `SessionEnd`: 0.3 to 0.5 s later,
2.4 s for the session with a background command. Crashes and `kill -9`, where `SessionEnd` cannot
fire, were not tested.

## Answer

**Yes for both launchers.** `SessionEnd` fired for every way a session ended: archive, `/clear`,
⌘Q (all sessions, even after `Claude.app` had exited), Ctrl+C and closing the tab. `NOTE_EXIT` on
the hook's parent PID (`CLAUDE_PID`, the Claude Code process itself) fires under Desktop's
`disclaimer` wrapper and in the terminal, 0.3 to 2.4 s after `SessionEnd`. What ING-5 can rely on:

| Launcher | Primary end signal | Backstop                         | Watch                                   |
| -------- | ------------------ | -------------------------------- | --------------------------------------- |
| Desktop  | `SessionEnd`       | `NOTE_EXIT` on the hook's `PPID` | the agent, not `disclaimer` or `Claude` |
| Terminal | `SessionEnd`       | `NOTE_EXIT` on the hook's `PPID` | the agent, not the shell                |

Not ends: Desktop's Stop button and Esc (no hook, the process lives on), and the terminal's `/clear`
(the process lives on, hosting a new session).

## Consequences

- **ING-5** (plan updated): watch the hook's `PPID`, one registration per process, not per session:
  in the terminal one process hosts consecutive sessions (`/clear`), so its exit ends every session
  still open on it; in Desktop a resumed session has a new PID, so `session.started` re-registers
  it, and a resume revives an Ended session (the reducer already allows this). An exit up to a few
  seconds after `SessionEnd` is normal.
- **Spec question Q46** (new): Desktop's `/clear` successor reports `SessionStart` `startup` with
  the host session id of the session it replaces, so the current linking rule (own only when first
  or `clear`/`resume`) nests it under its own predecessor and drops its Desktop title.
- **Q5** (events while Nakama is not running): Desktop starts processes lazily after a relaunch, so
  startup reconciliation will often find no process for a Desktop session that is still listed in
  Desktop; Ended is right for it until it resumes.
