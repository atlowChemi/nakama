# CNV-P1: transcript line types

- **Date and versions:** 2026-12-03. macOS 26.4.1. Terminal Claude Code 2.1.332. Claude Desktop
  with its bundled Claude Code 2.1.334 (Agent SDK 0.3.334). Each transcript line carries its writer's
  `version`. Nakama `main` at `e5db9e5`, with the [M3 probe kit](M3-probe-steps.md).
- **Issue:** [#50](https://github.com/atlowChemi/nakama/issues/50)
- **Question:** which transcript line types and fields does the conversation view need, for tool
  calls, errors, compaction, sub-agents, messages from other sessions and answered questions? Where
  does Desktop differ from the terminal? Which usage fields does each assistant message carry
  (USG-5)?

## Setup

The owner ran rows C-1 to C-8 of the [M3 probe steps](M3-probe-steps.md), and the RPL-P1 to
RPL-P3 rows, in one terminal and one Desktop session. A second terminal session sent C-7's message,
and two sessions bypassing permissions ran RPL-P2. The kit copied every transcript, sub-agent
transcripts included, before cleanup; they were read in place and are not committed.

| Label | Launcher | Lines | Sub-agent files | Rows                            |
| ----- | -------- | ----- | --------------- | ------------------------------- |
| T1    | terminal | 401   | 1               | RPL-P1, C-1 to C-8, RPL-P3      |
| D1    | Desktop  | 337   | 1               | RPL-P1, C-1 to C-5, C-8, RPL-P3 |
| T2    | terminal | 75    | 0               | C-7, the sender                 |
| T3    | terminal | 91    | 0               | RPL-P2, bypassing permissions   |
| D2    | Desktop  | 41    | 0               | RPL-P2, bypassing permissions   |

**Fixtures** in [`fixtures/cnv-p1/`](fixtures/cnv-p1/):

- `cli-transcript-lines.jsonl` and `desktop-transcript-lines.jsonl`: one sanitized sample of each
  line kind, with how many lines of that kind the sessions wrote and the union of their keys. Text is
  a placeholder (`<text>`, `<thinking>`, `<input>`, `<tool output>`); field names, enum values,
  numbers and booleans are kept. Large records the view skips (`api-request` parameters, prompt
  snapshots, tool lists) are `<omitted>`.
- One hook timeline per C row and launcher, in the usual fixture format.

## Observations

### Line kinds

Every line is one JSON object with a `type`. Most conversation lines also have `uuid`,
`parentUuid`, `sessionId`, `timestamp`, `cwd`, `entrypoint` (`cli` or `claude-desktop`), `version`,
`gitBranch`, `isSidechain` and `userType`.

| `type`                                         | Terminal | Desktop | What it is                                                                                               |
| ---------------------------------------------- | -------- | ------- | -------------------------------------------------------------------------------------------------------- |
| `user`                                         | yes      | yes     | Prompts, tool results, meta and slash-command lines (below)                                              |
| `assistant`                                    | yes      | yes     | One content block per line: `text`, `thinking` or `tool_use`                                             |
| `system`                                       | yes      | yes     | `compact_boundary`, `stop_hook_summary`; terminal also `informational`, `local_command`, `turn_duration` |
| `attachment`                                   | yes      | yes     | Context Claude Code added; most are not for display (below)                                              |
| `queue-operation`                              | yes      | yes     | `enqueue`, `dequeue`, `remove` of queued prompts and peer messages                                       |
| `custom-title`                                 | yes      | yes     | The session's name (`customTitle`), from `/rename` or Desktop                                            |
| `ai-title`                                     | yes      | no      | A generated title (`aiTitle`)                                                                            |
| `agent-name`                                   | yes      | yes     | The name peers use (`agentName`)                                                                         |
| `last-prompt`                                  | yes      | yes     | The last prompt's text and leaf `uuid`                                                                   |
| `permission-mode`, `mode`                      | yes      | no      | The mode after each change (`permissionMode`)                                                            |
| `session-owner`                                | yes      | no      | Account and organization ids: never read or shown                                                        |
| `relocated`                                    | no       | yes     | `relocatedCwd`, Desktop's session folder                                                                 |
| `tools-used`, `cost-state`                     | yes      | yes     | Tool names used; running cost and per-model usage                                                        |
| `file-history-snapshot`, `-delta`              | yes      | yes     | Checkpoints for rewinding files                                                                          |
| `api-request`, `-blob`, `-shape`, `atis-latch` | yes      | yes     | Request bookkeeping: skip                                                                                |

Counts per kind are in the fixtures. A parser must skip and count unknown kinds (CNV-1).

### Prompts and turns

A `user` line whose `message.content` is a string starts a turn. Its `origin.kind` and
`turnOrigin` say who wrote it:

| `origin.kind`       | `turnOrigin`        | `promptSource`                      | Content                                      |
| ------------------- | ------------------- | ----------------------------------- | -------------------------------------------- |
| `human`             | `human`             | `typed` (terminal), `sdk` (Desktop) | The user's prompt                            |
| `peer`              | `peer`              | `system`, with `isMeta: true`       | Wrapped message from another session (below) |
| `task-notification` | `task_notification` | `system`                            | A `<task-notification>` block (below)        |

Desktop's human prompts also have `clientPlatform: "desktop_app"`. Prompts carry `turnPosition`
(`promptIndex`, `turnIndex`) and `permissionMode`.

Other `user` lines with string content, all to be hidden or shown as small notes:

- `isMeta: true` lines: `<system-reminder>` text Claude Code adds, and `<local-command-caveat>`.
- Slash commands typed in the session: `<command-name>/compact</command-name>…` and
  `<local-command-stdout>…</local-command-stdout>` lines. The terminal wrote `/rename` as `system`
  lines with `subtype: "local_command"` instead.
- After an interrupt, a `user` line with a `text` block `[Request interrupted by user for tool use]`.

### Tool calls and results

A `tool_use` block (`id`, `name`, `input`) is answered by a later `user` line holding a
`tool_result` block with the same `tool_use_id`, plus `toolUseResult` (the tool's structured
result, as in `PostToolUse`'s `tool_response`) and `sourceToolAssistantUUID`. A failed call has
`is_error: true`; its content is the error text (C-2: `Exit code 1` and the shell's message). Its
hook is `PostToolUseFailure`, not `PostToolUse`, in both launchers, with `error` (the same text),
`is_interrupt: false` and `duration_ms`. C-6's
blocked `sleep` came back as `<tool_use_error>Blocked: …`, and Claude retried it with
`run_in_background`.

### Who decided a tool call

The `tool_result` line says who let the call run, or stopped it:

| Fields                                                                                          | Meaning                                      |
| ----------------------------------------------------------------------------------------------- | -------------------------------------------- |
| `permissionDecision: {decision: "accept", source: "config", reasonType: …}`                     | A rule, the mode, or a read-only command     |
| `permissionDecision: {decision: "accept", source: "user_temporary", grantScope: "once"}`        | The user allowed it once in the session      |
| `permissionDecision: {decision: "accept", source: "hook", reasonType: "hook"}`                  | A `PermissionRequest` hook allowed it        |
| `permissionDecision: {decision: "reject", source: "hook"}`, `toolDenialKind: "permission-rule"` | A hook denied it; content `Error: <message>` |
| `toolDenialKind: "user-rejected"`, `toolDenialBeforeRun: true`                                  | The user said No, or pressed Esc             |

An `attachment` of type `hook_permission_decision` (`decision`, `toolUseID`, `hookEvent`) also marks
a hook's decision. Desktop's `tool_result` lines add `toolResultScreened`.

### Sub-agents and background work

Sub-agents ran in the background by default (C-4) in both launchers. The `Agent` call returned at
once with `toolUseResult: {isAsync: true, status: "async_launched", agentId, description, …}`; the
parent's turn ended, and when the sub-agent finished, a new turn began with a `task-notification`
prompt. The hooks come in this order in both launchers: the parent's `Stop` first, while the
sub-agent still runs; then the sub-agent's tool hooks and its `SubagentStop`; then the new turn's
`UserPromptSubmit` with the notification, under a new `prompt_id`. The notification:

```xml
<task-notification>
<task-id>(the Agent call's agentId)</task-id>
<tool-use-id>(the Agent call's tool_use id)</tool-use-id>
<output-file>…</output-file>
<status>completed</status>
<summary>…</summary>
<note>…</note>
<result>…</result>
<usage><subagent_tokens>…</subagent_tokens><tool_uses>…</tool_uses><duration_ms>…</duration_ms></usage>
</task-notification>
```

A background shell command (C-6) ends the same way, with `task-id` the call's `backgroundTaskId`
and only `output-file`, `status` and `summary`. **Attribution works in both launchers:** `task-id`
equals the `Agent` result's `agentId` and the `agent_id` of `SubagentStart` and `SubagentStop`;
`tool-use-id` is the launching call. The `Agent` call's `input.description` names it.

The sub-agent's own lines are in `<session id>/subagents/agent-<agentId>.jsonl`, with
`isSidechain: true` and `agentId`; beside it, `agent-<agentId>.meta.json` holds `agentType`,
`description`, `toolUseId` and `finished` (Desktop also writes a `.prefix.json`). The sub-agent's
hooks carry the parent's `session_id` with `agent_id` and
`agent_type`. The parent's transcript holds none of them.

### Messages from other sessions

The transcript keeps the **wrapped** text the model saw, not the raw message:

- **An inbox message (Nakama's kind, C-5):** a `user` line with `origin: {kind: "peer", from:
  "unknown", verifiedPeerPid}`, `isMeta: true` and `sentAtMs`. Its content starts "Another Claude
  session sent a message:", then the raw text, then Claude Code's paragraph telling the model it was
  not typed by the user and that a peer cannot grant escalation.
- **A message during a turn (C-6b):** a `queue-operation` `enqueue` with the raw text when it
  arrives, then `remove` with `reason: "absorbed_mid_turn"`, and an `attachment` of type
  `queued_command` holding the raw `prompt`, its `origin` and a `delivery_id`. The model saw it
  inside a `<system-reminder>`: "Another Claude session sent a message while you were working:",
  the text, and the same paragraph. No `user` line is written for it. Its `UserPromptSubmit` fires
  0.1 s after the running tool's `PostToolUse`, with the same `prompt_id` as the turn it joined,
  and the turn ends with one `Stop` (terminal only; see Not tested).
- **A real peer's message (C-7, `SendMessage`):** `origin` adds `from: "uds:…sock"` (its reply
  address), `name` (the sender's session name), `msg_id`, `fromMode` (`prompting`), `body` (the raw
  text), `hopChain` and `verifiedLocal: true`. The content is wrapped in
  `<cross-session-message from="…" from-name="…" from-mode="…">`.

The `UserPromptSubmit` hook gets only the raw text for an inbox message, and the
`<cross-session-message>` envelope for a real peer's (C-5 and C-7). So the
wrapper the model sees is always there: in both cases, idle or busy, the peer paragraph is part of
what the model reads.

### Compaction

`/compact` (C-8) wrote, in both launchers: the slash-command lines; a `system` line with
`subtype: "compact_boundary"`, `content: "Conversation compacted"`, `logicalParentUuid` and
`compactMetadata` (`trigger`, `preTokens`, `postTokens`, and more); then a `user` line with
`isCompactSummary: true` and `isVisibleInTranscriptOnly: true`, holding the summary. Lines before
the boundary stay in the file. The hooks, in both launchers: `PreCompact` (`trigger: "manual"`),
then a `SubagentStop` with an empty `agent_type` and no `SubagentStart` before it, then
`SessionStart` with `source: "compact"`, then `PostCompact`. A `SubagentStop` with no matching
`SubagentStart` is not a sub-agent of the conversation.

### Plans and todos

- **Desktop** keeps its plan with `mcp__ccd_turn__update_plan` tool calls: `input.items` is a list
  of `{content, status}`, or later calls send `advance`, `done` or `start`. Its result text says
  which step is in progress ("Plan updated: step 2 of 2 is in progress."). Desktop turns end with
  `mcp__ccd_turn__wrap_up` (`recap`, and optionally `ask` and `actions`).
- **The terminal** (2.1.332, with the probe's config) had no todo or task tool: C-3 found none, and
  C-3b's `ToolSearch` for `TaskCreate` and `TaskUpdate` matched nothing. Claude wrote the list as
  markdown text.

### Usage per assistant message

Each `assistant` line's `message.usage` has `input_tokens`, `output_tokens`,
`cache_creation_input_tokens`, `cache_read_input_tokens`, `cache_creation`
(`ephemeral_5m_input_tokens`, `ephemeral_1h_input_tokens`), `output_tokens_details`
(`thinking_tokens`), `server_tool_use` (`web_search_requests`, `web_fetch_requests`),
`service_tier`, `speed`, `inference_geo`, `fallback_credit` and `iterations` (per-iteration counts).
The model is `message.model`; the terminal and Desktop have the same fields.

**One API response is written as several lines**, one per content block, and each repeats the same
`usage`: 35 of 89 responses here had more than one line. Count usage once per `message.id` (or
`requestId`), never per line.

### Other lines

- `system` `stop_hook_summary` at each turn's end (`hookCount`, `hookErrors`,
  `preventedContinuation`); the terminal adds `turn_duration` (`durationMs`, `messageCount`).
- `system` `informational` (terminal): notices shown in the session, such as auto mode's
  explanation and RPL-P2's held-message warnings, with a `level`.
- `attachment` types seen: `queued_command`, `hook_permission_decision`, `hook_success`,
  `hook_additional_context`, `file`, `date`, `model`, `environment`, `session_context`,
  `auto_mode`, `auto_mode_exit`, `thinking_drop`, `credential_org`, `remote_session_change`,
  `prompt_snapshot`, and tool, skill, agent and MCP listings. Only `queued_command` belongs in the
  conversation; the rest are context.

### Not tested

- C-6 (a message during a busy turn) ran in the terminal only, not in Desktop.
- C-7 (a real peer's `SendMessage`) ran in the terminal only, as the steps planned.

## Answer

**Line types to support (CNV-1):**

| Item in the view                      | From                                                                                                 |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| User prompt                           | `user`, string content, `origin.kind: "human"`                                                       |
| Message from another session          | `user`, `origin.kind: "peer"`; or `attachment` `queued_command` with a peer `origin`                 |
| Sub-agent or background result        | `user`, `origin.kind: "task-notification"`, joined to its call by `tool-use-id`                      |
| Assistant text                        | `assistant` `text` blocks                                                                            |
| Thinking (collapsed)                  | `assistant` `thinking` blocks                                                                        |
| Tool call, its result and who decided | `assistant` `tool_use`, joined to `user` `tool_result` by id; `permissionDecision`, `toolDenialKind` |
| Interrupt                             | `user` `text` block `[Request interrupted by user for tool use]`                                     |
| Compaction                            | `system` `compact_boundary`, then the `isCompactSummary` line (collapsed)                            |
| Slash command                         | `<command-name>` and `<local-command-stdout>` lines, or `system` `local_command`                     |
| Notice                                | `system` `informational` with its `level`                                                            |
| Title                                 | Latest `custom-title`, else `ai-title`                                                               |
| Mode                                  | Latest `permission-mode` (terminal); the prompts' `permissionMode` (both)                            |
| Plan (Desktop)                        | `mcp__ccd_turn__update_plan` calls                                                                   |

Skip, counting by kind: `isMeta` reminders and caveats, other attachments, `queue-operation` (except
as the "queued" signal), `file-history-*`, `api-request*`, `atis-latch`, `tools-used`,
`cost-state`, `last-prompt`, `agent-name`, `relocated`, and `session-owner`, whose account ids must
never be read into Nakama.

**Desktop differs** in: `promptSource: "sdk"` and `clientPlatform`; no `ai-title`, `mode`,
`permission-mode`, `session-owner`, `turn_duration` or `informational` lines; `relocated` lines;
`toolResultScreened`; its `update_plan` and `wrap_up` tool calls.

## Consequences

- **CNV-1:** parse the kinds above into conversation items, keyed by `uuid`; join tool results and
  task notifications to their calls; count unknown kinds. Fixtures: `fixtures/cnv-p1/`.
- **CNV-3, decided by the user during the run:**
  - A `task-notification` turn shows as a collapsible sub-agent or background-command result, not a
    user message, labelled with the `Agent` call's description (or the command's) when its
    `tool-use-id` matches a call, and as "Background task" otherwise.
  - A message Nakama sent shows as the user's own message with a small "Sent from Nakama" mark,
    without the wrapper or the peer paragraph. Nakama matches it by what it recorded sending (text,
    time, target session) against the peer line's raw text: the hook prompt, or the transcript
    content between the wrapper's first line and the peer paragraph, or the `queued_command`'s
    `prompt`.
  - Any other peer message shows as a "Message from another session" card, labelled with
    `origin.name` when there is one.
  - Thinking is collapsed; the compaction summary is collapsed under a "Conversation compacted"
    divider; Desktop's `update_plan` and `wrap_up` calls are not shown as tool calls (the plan goes to
    the rail, the recap is the turn's last text).
- **CNV-3:** a tool call allowed or denied by Nakama's hook can say so (`source: "hook"`).
- **CNV-4:** plan progress comes from Desktop's `update_plan`. Terminal sessions in 2.1.332 have no
  todo tool, so their rail shows no plan.
- **USG-5:** count usage once per `message.id`; the fields above are the same in both launchers.
- **RPL-4:** Delivered is the matching peer `user` line or `queued_command` attachment (or the
  `UserPromptSubmit`); a `queue-operation` `enqueue` with the same text means it is waiting behind a
  busy turn or an open question.
- **Privacy:** `session-owner` and the `credential_org` attachment hold account and organization
  details. CNV-1 must not copy them into items, logs or errors.
