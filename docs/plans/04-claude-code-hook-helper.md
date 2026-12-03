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
  400 ms watchdog, since it holds until the user answers or Claude Code's hook timeout ends it
  (spec questions Q2 and Q82).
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

### HKH-P1b · Second capture: compaction, sub-agents, elicitation, AskUserQuestion

- **Issue:** [#189](https://github.com/atlowChemi/nakama/issues/189)
- **Kind:** probe
- **Stage:** M2
- **Blocked by:** none
- **Build:** The rest of HKH-P1, whose capture ran without seven hooks installed and left no record
  of its `AskUserQuestion` and `/compact` steps (`/compact` was not run). A second debug-helper
  capture in a Desktop Code session and a terminal session using the default permission mode, with
  `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`, `SubagentStart`
  and `SubagentStop` added by hand (Nakama-helper entries like the others) for the capture and
  removed after it. Scenarios: a manual `/compact` while idle, and a compaction mid-turn if
  auto-compaction can be triggered (does `SessionStart` `compact` fire mid-turn, and does `Stop` or
  `PostCompact` follow?); `AskUserQuestion` answered, and dismissed with Esc; a turn that runs a
  sub-agent, with a permission prompt inside it (agent fields on `PermissionRequest`); an MCP
  elicitation accepted and declined (an MCP server that elicits; a small test server in
  `docs/probes/scripts/` if none is at hand); a permission Claude Code denies on its own (a deny
  rule); parallel tool calls with two permission prompts open at once (Q7 rule 2). Record each
  launcher's Claude Code version (Desktop's bundled one and the terminal's, Q45).
- **Touches:** `docs/probes/HKH-P1b-second-capture.md`, `docs/probes/fixtures/hkh-p1b/`
- **Tests:** Recorded sanitized payloads become fixtures for HKH-3 and HKH-6.
- **Done when:** The write-up says, per Claude Code version, which of the seven hooks fire and with
  which fields, whether `SessionStart` `compact` fires mid-turn and what follows it,
  `AskUserQuestion`'s payload and resolution, and whether two permission prompts can be open at
  once and what ties a sub-agent's `PermissionRequest` to its call.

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
- **Blocked by:** HKH-2, HKH-P1, HKH-P1b
- **Build:** `PermissionRequest` and `Notification` (`permission_prompt`) to `attention.requested`
  (permission, with tool and summary), forward only (holding is RPL-1); `PreToolUse` for
  `AskUserQuestion` to `attention.requested` (question with options); `Elicitation` and
  `ElicitationResult` to a question attention and its resolution; matching `PermissionRequest` to
  its open `PreToolUse` (bounded number of open calls) and the dedup key from HKH-P1, so the backend
  records one attention. `PermissionRequest` prints `{}` on every path (in place since HKH-2, which
  prints it before reading stdin). From [HKH-P1](../probes/HKH-P1-permission-events.md):
  `PermissionRequest` has no `tool_use_id`; it follows its `PreToolUse` within 2 to 221 ms (6 to
  221 in HKH-P1, 2 to 192 in HKH-P1b) with the same `session_id`, `prompt_id`, `tool_name` and a byte-identical `tool_input`. So the helper adds
  a digest of the raw `tool_input` bytes (never the input) to `tool.started` and to the permission
  `attention.requested`, and the backend keys the attention by the matched call's `tool_use_id`
  (no match: session and `prompt_id`; `prompt_id` can be absent). The match works from both sides,
  in either arrival order, like the host links in `store/links.rs`: `PreToolUse` is async and
  `PermissionRequest` is waited for (Q34), so `attention.requested` can arrive before its
  `tool.started`; a later `tool.started` with the same session, `prompt_id`, tool name and digest
  re-keys the open attention to its `tool_use_id`. `Notification`
  (`permission_prompt`) fires only when the prompt is still open after 6 s and carries only
  `session_id` and `prompt_id`: it updates that attention, and opens one only when none is open.
  Deny and Esc fire no hook, so the attention closes on the next `turn.started` (Q7). `idle_prompt`,
  `auth_success` and `elicitation_response` stay unmapped. From
  [HKH-P1b](../probes/HKH-P1b-second-capture.md):
  - **`AskUserQuestion`** fires a `PermissionRequest` for the same call 2 to 5 ms later. It
    joins the question that `PreToolUse` opened (same digest), as an update; it never adds a
    permission attention. `PreToolUse` carries `tool_input.questions[]` (`question`, `header`,
    `multiSelect`, `options[].label` and `description`). `PostToolUse` carries the `answers`. Esc
    fires nothing.
  - **Sub-agent calls** carry `agent_id` and `agent_type` on `PreToolUse` and `PermissionRequest`.
    `agent_id` joins the match key. A background sub-agent's permission prompt can come after the
    turn's `Stop`, so an attention opens whatever the turn state (Q48). An attention that carries an
    `agent_id` closes only on its own call's events (`tool.finished`, `attention.resolved`) or on
    that sub-agent's `SubagentStop`, never on a turn end or a new prompt, which belong to the main
    agent.
  - **`Elicitation`** opens a question with the form's `message`, `mcp_server_name`, and the
    `requested_schema` field titles and enums. The `ElicitationResult` for the same session,
    `prompt_id` and `mcp_server_name` closes it, whatever its `action`. No `Notification` fires
    while a form is open. Desktop declines every elicitation 21 to 26 ms after it opens (Q47).
  - **`PostToolBatch` is not mapped.** The only calls it settles alone are ones a rule refused, and
    those never fire `PermissionRequest`, so they open no attention. A user's Deny ends the batch
    with no hook at all.
  - Calls in one agent's batch ask for permission one at a time, so two of its permission
    attentions were never open at once (Q7 rule 2). A main agent and a background sub-agent each
    with one open was not tested, so attentions stay keyed per call, not one per session.
- **Touches:** `crates/nakama-helper/src/hook/**`, `crates/nakama-core/src/reducer*`
- **Tests:**
  - Golden tests from the HKH-P1 and HKH-P1b fixtures (`docs/probes/fixtures/hkh-p1/`,
    `hkh-p1b/`).
  - Both hooks for one prompt produce one attention.
  - A `PermissionRequest` whose `PreToolUse` was lost still opens one.
  - A `PermissionRequest` that arrives before its `tool.started` is re-keyed to the call when it
    arrives.
  - A denied prompt stays open until the next prompt.
  - `AskUserQuestion` gives one question attention, not a question and a permission.
  - A sub-agent's permission after `Stop` shows Needs you, and stays open across the main agent's
    next prompt and `Stop` until its call finishes or its `SubagentStop`.
  - An `ElicitationResult` closes its question.
- **Done when:** A permission prompt or question in a real session shows the session as Needs you.
- **As built:** The helper (`hook/attention.rs`, `hook/mapping.rs`) sends the first 16 bytes of
  the SHA-256 of `tool_input`'s exact text, as hex, on `tool.started` and the permission
  `attention.requested` (`input_digest`), with `prompt_id` and `agent_id`; `tool.finished`
  carries `agent_id`. `AskUserQuestion`'s `PreToolUse` sends the question (its first question,
  with options) as `attention.requested` with the call id instead of `tool.started`; its
  `PermissionRequest` sends the same question without the id. `Notification`
  (`permission_prompt`) is an `attention.requested` with `reminder: true`. `Elicitation` and
  `ElicitationResult` send nothing when `CLAUDE_CODE_ENTRYPOINT` is `claude-desktop` (Q47);
  elsewhere the form's message is the question and its fields' `enum` values the options, and the
  result names the server and prompt. `SubagentStop` (not a compaction's) is mapped to
  `session.updated`, since it closes a sub-agent's waits; `SubagentStart` stays with HKH-6. The
  reducer (`reducer/state/attention.rs`) keeps every request until a turn start or the
  sub-agent's stop settles it, and works the open waits out from what it keeps, so the result
  is the same in any arrival order: requests are grouped into one wait per call (a request
  stamped before its own async `PreToolUse` is tied to the call that starts after it; the
  helper stamps every hook before reading stdin); an agent asks one thing at a time, so a newer
  wait of the same agent closes an older one (an MCP form shows its call's permission was
  given). A sub-agent's wait also closes when it starts another call, or at the next main prompt
  when it was asked inside a main turn that never ended (Esc at a foreground sub-agent). The session is Needs you while any wait is open, at most one
  per agent, and `SessionSummary` carries the oldest (`attention`) and all of them
  (`attentions`), each with `agent_id` and `mcp_server`. `STATE_FORMAT` 7.

### HKH-4 · Desktop enrichment

- **Issue:** [#24](https://github.com/atlowChemi/nakama/issues/24)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2, HKH-P2
- **Build:** One isolated module: `wrap_up` question and options so the next `Stop` maps to Needs you
  (question); `update_plan` to a `session.updated` with plan steps and progress. The module
  (`hook/desktop.rs`) already exists: it reads Desktop's host session id and title from the
  environment (PRD 04 FR-5b) and the session a start tool started (FR-9a). From
  [HKH-P2](../probes/HKH-P2-agent-needs-input.md): `agent_needs_input` never fires in Desktop, so
  there is no alternative path. Desktop calls `wrap_up` at the end of most turns; only a call with a
  non-empty `ask` is a question (`actions[].label` are the options, `blocked: true` came with it), and
  one with `recap` only is ignored. It arrives about 1.4 s before `Stop`; when the turn ends without
  `Stop` (Desktop's Stop button), the pending question is dropped at the next `turn.started`. A
  clicked option arrives as a `UserPromptSubmit` whose prompt is its label. Titles (spec question
  Q44): `CLAUDE_CODE_SESSION_NAME` was never set; Desktop's generated title comes in
  `session_title` on `UserPromptSubmit` from the second prompt and on `SessionStart` (`resume`),
  which HKH-2 already forwards; treat Desktop's placeholder "New session" as no title.
- **Touches:** `crates/nakama-helper/src/hook/desktop*`
- **Tests:** PRD 04 AC-6 with fixtures (`docs/probes/fixtures/hkh-p2/`): a `wrap_up` with `ask` then
  `Stop` is Needs you with options; a `recap`-only `wrap_up` then `Stop` is Idle; "New session"
  gives no title.
- **Done when:** A Desktop question shows as Needs you with options, and plan progress is stored.
- **As built:** In `hook/desktop.rs`. `wrap_up`'s `PreToolUse` with a non-blank `ask` is sent as
  an end-of-turn question (`attention.requested`, origin `end_of_turn`, the call id, `actions[]`
  labels as options, skipping buttons that run an app `action` such as `commit`) instead of
  `tool.started`; `recap` is never read. The reducer shows an
  end-of-turn question only once a newer `turn.finished` is in, so the session stays Working for
  the 1.4 s before `Stop`, and a turn stopped without `Stop` never shows it; the next prompt (a
  clicked button) closes it. A prompt that begins with `<task-notification>` (Claude Code's own
  report of finished background work) is sent with `task_notification: true`; its turn, and the
  calls in it, leave the question open (Q48 proposal 3). `update_plan`'s `items` are sent as `session.updated` `plan`
  (steps with an unknown status are skipped); `advance`, `done` and `start` (not recorded by
  HKH-P2; shapes from Desktop's tool description) as an additive `plan_change`, which the reducer
  applies in order on top of the newest full plan, whatever order they arrive in.
  `SessionSummary.plan` carries the result. `session_title` "New session" from Desktop's own
  Claude Code (`CLAUDE_CODE_ENTRYPOINT` `claude-desktop`) reads as no title (Q44).
  `STATE_FORMAT` 8.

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
  As built (`hook/guards.rs`): a run is Claude Code's own when `CLAUDE_PID` is the helper's parent
  (ING-P1: all 160 recorded hook runs), or when `CLAUDE_CODE_SESSION_ID` is the payload's
  `session_id` (a hook command that does not `exec` the helper; the agent is then `CLAUDE_PID`).
  The parent is read before stdin, and a helper `launchd` adopted takes `CLAUDE_PID` only when
  no session id in the environment marks the variables as another session's. An own run is
  Claude Code, or a background job when `CLAUDE_JOB_DIR` is set (inherited by a job's shell
  commands, so a `claude -p` a job runs counts as one too). Otherwise a known agent's hook marker
  names it (Grok `GROK_HOOK_EVENT` or `GROK_SESSION_ID`, Devin `DEVIN_PROJECT_DIR`, Cursor
  `CURSOR_PROJECT_DIR`, from their documentation, not captured), and it forwards none of Claude
  Code's variables. With no `CLAUDE_PID` at all, `CLAUDE_CODE_ENTRYPOINT` (old version or scrubbed
  environment) still means Claude Code. Last, the parent's executable path (`nakama-proc`, one
  system call): a file named `claude` (Desktop's bundled app, a CLI on the `PATH`) or
  `…/claude/versions/<version>` (the native installer, whose process name is the version) is
  Claude Code; anything else, npm's `node` included, is an unknown tool named by its process name.
  A run whose inherited `CLAUDE_PID` is another process names that Claude Code session
  (`CLAUDE_CODE_SESSION_ID`) as its `parent_session`. The inbox socket is trusted only when its
  file is named after the agent's PID (`<pid>.sock`, seen for Desktop's bundled Claude Code and a
  terminal one). Background jobs are not tied to their dispatcher: no capture has recorded a job's
  environment, and a wrong link is worse than none. Not yet confirmed by a capture: background jobs'
  environment, the other agents' markers and payloads, and whether `CLAUDE_CODE_SESSION_ID` stays
  current in a session's shell after a terminal `/clear`, resume or fork.
- **Touches:** `crates/nakama-helper/src/hook/guards*`, `crates/nakama-proc` (the one `libproc` binding, shared with ING-7)
- **Tests:** Fixture environments for each case: background job labelled and tied to its dispatcher,
  each known importer labelled, an unknown importer labelled by process name, inherited socket path
  dropped, scrubbed environment still forwards.
- **Done when:** PRD 04 FR-12 to FR-15 are met.

### HKH-6 · Additional lifecycle hooks

- **Issue:** [#132](https://github.com/atlowChemi/nakama/issues/132)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-2, HKH-P1b
- **Build:** Map `SubagentStart` and `SubagentStop` to the session's running sub-agents
  (`session.updated`), keyed by `agent_id`, with `agent_type`. From
  [HKH-P1b](../probes/HKH-P1b-second-capture.md):
  - **Compaction never changes turn state.** A manual `/compact` fires no `UserPromptSubmit` and
    no `Stop`, so no turn is open around it. An auto-compaction runs mid-turn: `SessionStart`
    (`compact`) and `PostCompact` fire inside the turn, which goes on. So `PostCompact` must not end
    a turn, and HKH-2's mapping of `SessionStart` (`compact`) to `session.updated` stays.
    `PreCompact` and `PostCompact` stay unmapped, unless a "compacting" indicator is wanted; then
    `PreCompact` cannot open it alone, since one fired without a compaction following.
  - **Every compaction fires a `SubagentStop` with `agent_type: ""`** and no `SubagentStart`. It
    is not a sub-agent and is ignored.
  - **Background sub-agents outlive the turn.** `Stop`'s `background_tasks` lists them
    (`type: "subagent"`, `status: "running"`), and `SubagentStop` ends them. A finished background
    task starts a turn of its own, whose `UserPromptSubmit` prompt begins with
    `<task-notification>` (Q48).
  - Auto-compaction that thrashes ends the turn with `StopFailure` (`invalid_request`), already
    mapped to `turn.failed`.
- **Touches:** `crates/nakama-helper/src/hook/**`, `crates/nakama-core/src/reducer*`
- **Tests:** Golden tests from the HKH-P1b fixtures:
  - a manual compaction leaves an Idle session Idle;
  - an auto-compaction mid-turn leaves it Working;
  - a compaction's `SubagentStop` adds no sub-agent;
  - a background sub-agent shows as running after the turn's `Stop`, until its `SubagentStop`.
- **Done when:** Compaction never moves a session out of the status its turn implies, and sub-agent
  activity, background included, shows on the session.
- **As built:** `SubagentStart` and `SubagentStop` with a non-blank `agent_type` map to
  `session.updated` (`subagent`) in `hook/mapping.rs`; a blank type (a compaction) sends nothing.
  `Stop` adds `turn.finished.background_subagents`: the `background_tasks` of type `subagent`
  still running, each once (absent when `Stop` has no list; a task's description and command are
  never read). The reducer (`reducer/state/subagents.rs`) keeps each sub-agent's start, stop and
  type, and the newest list, and works the running set out at read time, so it is the same in any
  arrival order: started and not stopped, after the newest session start or end, and on the newest
  list if it started before it. A listed sub-agent runs even without its start; a stop always ends
  one. At most 256 sub-agents are kept per run; past that bound the result can depend on arrival order (a known limit). `SessionSummary.subagents` carries the running ones
  (`agent_id`, `agent_type`); Home does not show them yet. `PreCompact` and `PostCompact` stay
  unmapped, and the installer is unchanged: INS-8 already offers `SubagentStart` and
  `SubagentStop`. `STATE_FORMAT` 9.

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

### HKH-9 · Clear an answered permission that got no reminder

- **Issue:** [#208](https://github.com/atlowChemi/nakama/issues/208)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** HKH-3
- **Build:** Claude Code fires no hook when the user answers a permission prompt, so after Allow
  on a long command the session stayed Needs you until the command finished. `Notification`
  (`permission_prompt`) fires 6.0 to 6.2 s after `PermissionRequest` while the prompt is still
  open, and only then (HKH-P1, HKH-P1b), so a permission wait with no reminder well after that
  has been answered. The backend closes it (spec question Q54), and three follow-ups from the
  issue's review close other waits the hooks never report on.
- **Touches:** `crates/nakama-core/src/answered.rs`, `crates/nakama-core/src/ingest/**`,
  `crates/nakama-core/src/reducer/state/attention.rs`, the installer's health, the app's
  installer status, `crates/nakama-helper/src/hook/desktop.rs` (the `Agent` response).
- **Tests:** an allowed long command is Needs you until 8 s after the request, then Working; a
  prompt with its reminder stays Needs you; a denied prompt closes after the grace (also from the
  HKH-P1 timelines whose Deny or Esc left a prompt open 13 to 75 s); nothing is answered while
  the switch is off; a late reminder gives the same result in any arrival order (reducer tests,
  shuffle and property tests, and an ingest test over the socket).
- **Done when:** Allowing a long-running command shows the session as Working within about 8 s,
  and an unanswered prompt still shows Needs you.
- **As built:**
  - `crate::answered`: `GRACE` is 8 s. The store thread asks, after each batch it commits (and at
    startup, for stored sessions still waiting), when an answer is due; a thread of its own wakes
    then and has the store thread write the synthetic `attention.resolved` (`no_reminder: true`,
    the call's id, dated the request's time plus the grace, its id from the session, the call and
    that time, so it is stored once) as Nakama's own event, like retention's synthetic ends.
  - The reducer keeps it per call (`Call::answered`) and lets it close the wait only while no
    reminder joined the wait, worked out at read time, so a reminder that arrives after it keeps
    the wait open. Only permissions from `PermissionRequest` tied to their call are answered:
    not `AskUserQuestion`, MCP forms, end-of-turn questions, nor a request whose call is unknown.
  - The switch (`answered::Reminders`, `IngestServer::reminders`) is off until the app's
    installer turns it on, on each status check, from `Health::reminds_permissions`: the hooks
    target connected with Nakama's `Notification` hook in it, and hooks not blocked. Answers
    are scheduled whether or not it is on, and written only while it is; a session whose answer
    was due while it was off is tried again every 2 s (`answered::RETRY`), so a prompt waiting at
    launch, or arriving before the app's first check, is answered once it turns on.
  - Follow-ups from #208: a request is tied to a call that starts after it only within 5 s
    (`LOOK_AHEAD_MICROS`), so a request whose own `PreToolUse` was lost never ties to a much
    later call with the same input; a sub-agent known to run in the background (`tool.finished`
    of its `Agent` call gains `background_agent` from `status: "async_launched"`, or a turn end's
    `background_subagents` lists it) keeps its wait open across a prompt typed mid-turn; and the
    path for a main-agent call with no call id has a test of its own.
  - `STATE_FORMAT` 10.
