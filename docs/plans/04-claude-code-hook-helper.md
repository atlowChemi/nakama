# Plan 04: Claude Code hook helper

PRD: [04 Claude Code hook helper](../prd/04-claude-code-hook-helper.md)\
Milestone: [04 Claude Code hook helper](https://github.com/atlowChemi/nakama/milestone/4)

### HKH-1 · Helper binary skeleton

- **Issue:** [#19](https://github.com/atlowChemi/nakama/issues/19)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** SCH-1, FND-1
- **Build:** The `nakama` binary in `nakama-helper` with a `hook <HookName>` subcommand: capped stdin
  read, socket send with hard connect and write timeouts, no stdout or stderr output, exit 0 always.
  Kept small and fast to start (no async runtime on this path).
- **Touches:** `crates/nakama-helper/**`
- **Tests:** No socket: exit 0 under 50 ms; a socket that never reads: exit 0 under 500 ms; malformed
  stdin: exit 0; stdout and stderr empty in all cases (`PermissionRequest`'s `{}` is added in HKH-3).
- **Done when:** PRD 04 AC-3 and AC-4 pass.

### HKH-2 · Core hook mapping

- **Issue:** [#20](https://github.com/atlowChemi/nakama/issues/20)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** HKH-1
- **Build:** Mapping for `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`,
  `PostToolUseFailure`, `Stop`, `StopFailure` and `SessionEnd` to schema events; the field allowlist;
  per-tool one-line summaries; preview truncation; PID from the parent; inbox socket path from
  `CLAUDE_CODE_MESSAGING_SOCKET`. Deserialize the payload into a typed struct of the allowlisted
  fields and skip everything else with `serde::de::IgnoredAny`, not into `serde_json::Value`, which
  costs about 18 times the payload in memory. The hooks Claude Code waits for keep HKH-1's 400 ms
  watchdog, and async hooks get a longer one that matches their 5 s stdin budget (HKH-8). The task
  that makes `PermissionRequest` wait for a decision (HKH-3 or RPL-1) must still exempt it from the
  400 ms watchdog, since it holds for the permission hold time (spec question Q2).
- **Touches:** `crates/nakama-helper/src/hook/**`, fixtures
- **Tests:** Golden tests per hook from sanitized fixtures; 1 MB `PostToolUse` output stripped; no
  field outside the allowlist; PID test running the guard through `sh -c`.
- **Done when:** PRD 04 AC-1, AC-2, AC-5 and AC-7 pass.

### HKH-P1 · Probe: permission events in Desktop

- **Issue:** [#21](https://github.com/atlowChemi/nakama/issues/21)
- **Kind:** probe
- **Stage:** M2
- **Blocked by:** none
- **Build:** Repeat the hook probe in a Desktop Code session and a CLI session using the default
  permission mode. Record which of `PermissionRequest` and `Notification` (`permission_prompt`) fire,
  their order and timing, and their payloads. Also record which hooks fire when the user answers the
  prompt in the session, and when they interrupt a turn with Esc (spec question Q7). Also record, per
  Claude Code version, whether `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PostCompact`,
  `PreCompact`, `SubagentStart`, `SubagentStop` and `SessionEnd` fire and with which fields, and which
  fields tie a `PermissionRequest` to its `PreToolUse` (prior art: agent id, agent type, tool name
  and input). Also check an assumption HKH-2 made: `SessionStart` with `source: "compact"` can fire
  mid-turn (auto-compaction), so HKH-2 maps it to `session.updated` (facts only) rather than
  `session.started`, which would end the turn. Record when it fires, and whether a `Stop` or
  `PostCompact` follows.
- **Touches:** `docs/probes/HKH-P1-permission-events.md`
- **Tests:** Recorded sanitized payloads become fixtures for HKH-3.
- **Done when:** The write-up answers the probe question and proposes the dedup key (spec question
  Q4).

### HKH-P2 · Probe: `agent_needs_input` versus Desktop `wrap_up`

- **Issue:** [#22](https://github.com/atlowChemi/nakama/issues/22)
- **Kind:** probe
- **Stage:** M2
- **Blocked by:** none
- **Build:** In Desktop sessions that end turns with a question, log `Notification` hooks and
  `PreToolUse` for `mcp__ccd_turn__wrap_up`; compare timing and content.
- **Touches:** `docs/probes/HKH-P2-agent-needs-input.md`
- **Tests:** Recorded sanitized payloads.
- **Done when:** The write-up says whether `agent_needs_input` replaces the internal tool, and HKH-4's
  approach is fixed.

### HKH-3 · Attention mapping

- **Issue:** [#23](https://github.com/atlowChemi/nakama/issues/23)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2, HKH-P1
- **Build:** `PermissionRequest` and `Notification` (`permission_prompt`) to `attention.requested`
  (permission, with tool and summary), forward only (holding is RPL-1); `PreToolUse` for
  `AskUserQuestion` to `attention.requested` (question with options); `Elicitation` and
  `ElicitationResult` to a question attention and its resolution; `PostToolBatch` settling waits that
  fired no `Post*` hook; matching `PermissionRequest` to its open `PreToolUse` (bounded number of open
  calls) and the dedup key from HKH-P1, so the backend records one attention. `PermissionRequest`
  prints `{}` on every path (in place since HKH-2, which prints it before reading stdin).
- **Touches:** `crates/nakama-helper/src/hook/**`, `crates/nakama-core/src/reducer*`
- **Tests:** Golden tests from HKH-P1 fixtures; both hooks for one prompt produce one attention.
- **Done when:** A permission prompt or question in a real session shows the session as Needs you.

### HKH-4 · Desktop enrichment

- **Issue:** [#24](https://github.com/atlowChemi/nakama/issues/24)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2, HKH-P2
- **Build:** One isolated module: `wrap_up` question and options so the next `Stop` maps to Needs you
  (question); `update_plan` to a `session.updated` with plan steps and progress; or the
  `agent_needs_input` path if HKH-P2 says so. The module (`hook/desktop.rs`) already exists: it
  reads Desktop's host session id and title from the environment (PRD 04 FR-5b) and the session a
  start tool started (FR-9a).
- **Touches:** `crates/nakama-helper/src/hook/desktop*`
- **Tests:** PRD 04 AC-6 with fixtures.
- **Done when:** A Desktop question shows as Needs you with options, and plan progress is stored.

### HKH-5 · Tool detection and environment guards

- **Issue:** [#131](https://github.com/atlowChemi/nakama/issues/131)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2
- **Build:** Report every process that runs the hook, with the tool that ran it (spec question Q28):
  Claude Code; Claude Code background jobs (`CLAUDE_JOB_DIR`), tied to their dispatching session
  where possible; other CLIs that import `~/.claude/settings.json` hooks (Devin, Cursor, Grok and
  others, by environment markers), under their own name; unknown importers by process name. Trust the
  inbox socket path only when it belongs to the hook's own session; forward without variables an
  environment scrub removed. Until this lands (M1), HKH-2 labels a hook run with `CLAUDE_JOB_DIR`
  set as a background job, with no `parent_session`, and labels every other run as Claude Code,
  including other tools that import the hooks.
- **Touches:** `crates/nakama-helper/src/hook/guards*`
- **Tests:** Fixture environments for each case: background job labelled and tied to its dispatcher,
  each known importer labelled, an unknown importer labelled by process name, inherited socket path
  dropped, scrubbed environment still forwards.
- **Done when:** PRD 04 FR-12 to FR-15 are met.

### HKH-6 · Additional lifecycle hooks

- **Issue:** [#132](https://github.com/atlowChemi/nakama/issues/132)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2, HKH-P1
- **Build:** Map `PostCompact` (ending a turn that a manual compaction left open) and `SubagentStart`
  and `SubagentStop` (running sub-agents on the session) as confirmed by HKH-P1; leave `PreCompact`
  unmapped.
- **Touches:** `crates/nakama-helper/src/hook/**`, `crates/nakama-core/src/reducer*`
- **Tests:** Golden tests from HKH-P1 fixtures; a manual compaction without `Stop` leaves the session
  Idle, not Working.
- **Done when:** Sessions no longer stick in Working after a manual compaction, and sub-agent activity
  shows on the session.

### HKH-7 · Retry connect when the socket backlog is full

- **Issue:** [#163](https://github.com/atlowChemi/nakama/issues/163)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** ING-3
- **Build:** macOS caps the socket's accept backlog at 128, so in a burst of hook runs `connect` can
  fail with `ECONNREFUSED` while the app is alive. Retry `connect` on `ECONNREFUSED` and `EAGAIN`
  with a short backoff inside the connect budget (100 ms, or 500 ms for async hooks, HKH-8), only
  when the socket file exists; every other error still fails fast.
- **Touches:** `crates/nakama-helper/src/transport.rs`, `crates/nakama-helper/tests/`
- **Tests:** A listener that refuses the first connects, and a full backlog, still receive the event
  within the budget; a missing socket still returns within a few ms; 256 helper processes released
  at once against an ING-3 server held back until its backlog is full all deliver
  (`tests/burst.rs`).
- **Done when:** A burst of real helper processes larger than the backlog delivers every event.

### HKH-8 · Stdin budget by hook kind

- **Issue:** [#174](https://github.com/atlowChemi/nakama/issues/174)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2
- **Build:** Spec question Q33. Hooks installed `async` (every non-decision hook except `Stop`,
  `StopFailure` and `SessionEnd`) read stdin for up to 5 s, with the watchdog raised to match:
  Claude Code does not wait for them, so a multi-MiB `PostToolUse` is never dropped. The hooks
  Claude Code waits for keep 150 ms and the 400 ms watchdog. Async hooks also get 500 ms each to
  connect and write (100 ms for the others), so a burst past the accept backlog still delivers
  (Q33 records the risk). The installer and the helper share one async rule
  (`nakama_schema::hooks`); unknown hook names get the short budgets.
- **Touches:** `crates/nakama-helper/src/hook/**`, `crates/nakama-helper/src/deadline.rs`,
  `crates/nakama-schema/src/hooks.rs`, the installer's `runs_async`, `crates/nakama-helper/tests/`
- **Tests:** A 16 MiB `PostToolUse` through a pipe, 50 runs under load, 50 of 50 delivered; a sync
  hook still gives up at 150 ms; installer and helper agree on every hook name.
- **Done when:** No event is lost to a stdin budget on async hooks, and sync hooks are no slower.
