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
  stdin: exit 0; stdout and stderr empty in all cases.
- **Done when:** PRD 04 AC-3 and AC-4 pass.

### HKH-2 · Core hook mapping

- **Issue:** [#20](https://github.com/atlowChemi/nakama/issues/20)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** HKH-1
- **Build:** Mapping for `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`,
  `PostToolUseFailure`, `Stop`, `StopFailure` and `SessionEnd` to schema events; the field allowlist;
  per-tool one-line summaries; preview truncation; PID from the parent; inbox socket path from
  `CLAUDE_CODE_MESSAGING_SOCKET`.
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
  prompt in the session, and when they interrupt a turn with Esc (spec question Q7).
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
  `AskUserQuestion` to `attention.requested` (question with options); the dedup key from HKH-P1 so the
  backend records one attention.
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
  `agent_needs_input` path if HKH-P2 says so.
- **Touches:** `crates/nakama-helper/src/hook/desktop*`
- **Tests:** PRD 04 AC-6 with fixtures.
- **Done when:** A Desktop question shows as Needs you with options, and plan progress is stored.
