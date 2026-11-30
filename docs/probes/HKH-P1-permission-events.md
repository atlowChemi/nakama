# HKH-P1: permission events in Desktop and the terminal

- **Date and versions:** 2026-11-30. macOS 26.4.1 on Apple Silicon. Claude Desktop 7.37095.0
  with its bundled Claude Code 2.1.331 (Agent SDK 0.3.331); terminal Claude Code (the hook records
  carry no CLI version; 2.1.332 was installed when this was written, the same day). Nakama's debug
  helper at `0322b09` with the probe capture from #180.
- **Issue:** [#21](https://github.com/atlowChemi/nakama/issues/21)
- **Question:** "Repeat the hook probe in a Desktop Code session and a CLI session using the
  default permission mode. Record which of `PermissionRequest` and `Notification`
  (`permission_prompt`) fire, their order and timing, and their payloads. Also record which hooks
  fire when the user answers the prompt in the session, and when they interrupt a turn with Esc
  (spec question Q7)." Also, per Claude Code version, which of the additional hooks fire, which
  fields tie a `PermissionRequest` to its `PreToolUse`, and whether `SessionStart` with
  `source: "compact"` fires mid-turn. Done when "the write-up answers the probe question and
  proposes the dedup key (spec question Q4)".

## Setup

**Capture.** One capture covered HKH-P1, [HKH-P2](HKH-P2-agent-needs-input.md) and
[ING-P1](ING-P1-desktop-liveness.md): the debug helper's probe capture (see the
[probes README](README.md#capturing-real-hook-payloads-debug-helper-only)) recorded every hook run
for about 20 minutes, 160 records, none incomplete, with the kqueue liveness watcher running. The
owner ran the steps by hand, in the default "Ask permissions" mode, in a throwaway folder; Nakama's
own hooks were the only ones installed. The records carry no step labels; each step was matched by
its commands and timing. The analysis read the capture in place, printed no payload text from
sessions outside the throwaway folder (other Desktop sessions were open), and the capture was
deleted afterwards.

**Steps** (Part A in one Desktop Code session and in one terminal `claude`, with the same commands):

| Step | What the owner did                                                                          |
| ---- | ------------------------------------------------------------------------------------------- |
| —    | `echo …`: read-only, auto-approved, no prompt                                               |
| A1   | `touch <file>` → Allow                                                                      |
| A2   | `touch <file>` → Deny                                                                       |
| A3   | `touch <file>` → wait, then Allow                                                           |
| A4   | Esc while the prompt was still sending; then a new prompt, and Esc at the permission prompt |
| A5   | `sleep 30 && touch <file>` → Allow, then Stop (Desktop) or Esc (terminal) while it ran      |
| A6   | `AskUserQuestion` with three options, answered                                              |
| A7   | `/compact`                                                                                  |

**Hooks installed.** Nakama's set at `0322b09`: `SessionStart`, `UserPromptSubmit`, `PreToolUse`,
`PostToolUse`, `PostToolUseFailure`, `Notification`, `PermissionRequest`, `Stop`, `StopFailure`,
`SessionEnd`. `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`,
`SubagentStart` and `SubagentStop` were **not** installed, so this capture says nothing about them.

**Sessions** (labels as in the fixtures):

| Label | Launcher | Role                                                                         |
| ----- | -------- | ---------------------------------------------------------------------------- |
| S1    | Desktop  | Part A and Part B ([HKH-P2](HKH-P2-agent-needs-input.md)); ended by `/clear` |
| S2    | terminal | Part A; ended by `/clear`. Started logged out (below)                        |
| S3–S7 | both     | Session ends, in [ING-P1](ING-P1-desktop-liveness.md)                        |

**Fixtures.** Sanitized timelines of every step are in [`fixtures/hkh-p1/`](fixtures/hkh-p1/)
(format in [`fixtures/README.md`](fixtures/README.md)): `desktop-*` and `cli-*` for A1 to A5, and
`cli-login-failure`. Prompts, commands, paths, titles and ids are placeholders; field names, key
order, value types and timing are the capture's.

## Observations

### Which hooks fire, and when

Times in ms from the step's `PreToolUse`. `PR` is `PermissionRequest`, `N` is `Notification`
(`permission_prompt`).

| Step                | Desktop                                                           | Terminal                                                  |
| ------------------- | ----------------------------------------------------------------- | --------------------------------------------------------- |
| A1 Allow            | PR +170, `PostToolUse` +1,880, `wrap_up`, `Stop`                  | PR +16, `PostToolUse` +2,978, `Stop`                      |
| A2 Deny             | PR +176, **nothing** until the next prompt (13 s later)           | PR +6, **nothing** until the next prompt                  |
| A3 wait, Allow      | PR +221, N +6,227, `PostToolUse` +31,725, `wrap_up`, `Stop`       | PR +6, N +6,033, `PostToolUse` +20,652, `Stop`            |
| A4 Esc (sending)    | `UserPromptSubmit` only                                           | `UserPromptSubmit` only                                   |
| A4 Esc (at prompt)  | PR +200, **nothing** until the next prompt (20 s)                 | PR +12, **nothing** until the next prompt (75 s)          |
| A5 Allow, then stop | PR +210, N +6,215, `PostToolUse` +9,839, `wrap_up`, **no `Stop`** | PR +10, `PostToolUse` +1,634, `Stop` (task still running) |
| A6, A7              | no records                                                        | no records                                                |

Other permission prompts in the capture behaved the same: a Desktop `Write` (PR +13, allowed, see
HKH-P2) and the Desktop `sleep 60` in ING-P1's C3 (PR +170, N +6,173, allowed).

- **`PermissionRequest` fires on every prompt**, right after `PreToolUse`: 6 to 16 ms in the
  terminal, 13 to 221 ms in Desktop. 12 of 12 prompts.
- **`Notification` (`permission_prompt`) fires only for a prompt still open 6 seconds after
  `PermissionRequest`**: 6,003 to 6,027 ms in all four cases (three Desktop, one terminal; times
  rounded to the millisecond, as in the fixtures). Prompts
  answered or dismissed sooner (A1, A2, A4, the `Write`) got none. It is never the first signal.
- **Answering:** Allow fires the tool's `PostToolUse` (or `PostToolUseFailure`) when the tool ends.
  **Deny and Esc fire no hook at all**, in both launchers: no `PostToolUse`, no
  `PostToolUseFailure`, no `Stop`. The turn ends silently; the next hook is the next prompt's
  `UserPromptSubmit`. Esc while the prompt is still sending leaves a `UserPromptSubmit` with nothing
  after it. In the terminal, no `idle_prompt` followed an interrupt either (75 s with nothing).
- **Desktop's Stop button** (A5, and ING-P1's C1) is an interrupt like Esc: no `Stop`, the session
  keeps its process. Here it came after `wrap_up`, so a turn can call `wrap_up` and still end
  without `Stop`.
- **Background commands.** In both runs the model ran the `sleep` command with
  `run_in_background: true` (it was in `PreToolUse`'s and `PermissionRequest`'s `tool_input`).
  `PostToolUse` then fires at once, with `tool_response.backgroundTaskId`, and the terminal's
  `Stop` lists the command in `background_tasks` (`id`, `type: "shell"`, `status: "running"`,
  `command`, `description`). No hook fires when a background command ends or is killed; the file
  it would have created never appeared in either run.
- **A6 and A7 left no record.** Neither run has an `AskUserQuestion` tool call, a `/compact`, a
  `SessionStart` with `source: "compact"`, or any hook from the Part A sessions between A5 and
  Part B. The owner confirmed that A7 (`/compact`) was not run, and is not sure about A6; since
  every prompt fires `UserPromptSubmit`, A6 was most likely not run either. Both are in HKH-P1b's
  scenarios ([#189](https://github.com/atlowChemi/nakama/issues/189)).

### Payloads

`PermissionRequest` (both launchers, fields in this order): `session_id`, `transcript_path`, `cwd`,
`scratchpad_dir`, `prompt_id`, `permission_mode`, `effort.level`, `hook_event_name`, `tool_name`,
`tool_input`, `permission_suggestions`. It has **no `tool_use_id`**, and no `agent_id` or
`agent_type` (only the main agent ran here). `permission_suggestions` holds Claude Code's offered
rules: `addRules` (`toolName`, `ruleContent`, `behavior: "allow"`, `destination: "localSettings"`),
`addDirectories` and `setMode` (`acceptEdits`); which ones appear depends on the tool.

`Notification`: `session_id`, `transcript_path`, `cwd`, `scratchpad_dir`, `prompt_id` (present on
`permission_prompt`, absent on `idle_prompt`), `hook_event_name`, `message`, `notification_type`.
No tool fields. The message names the tool only in Desktop: "Claude needs your permission to use
Bash" against "Claude needs your permission".

Types seen: `permission_prompt` (4), `idle_prompt` (2, terminal only, 60 s after a `Stop` or a
`/clear`, see HKH-P2) and `auth_success` (1).

### What ties a `PermissionRequest` to its `PreToolUse`

For all 12 prompts, the matching `PreToolUse` had the same `session_id`, `prompt_id` and
`tool_name`, and a **byte-identical `tool_input`** (same keys, same order, same text). It was
always the newest open call of that session; no two prompts were open at once (parallel tool calls
were not exercised). `Notification` (`permission_prompt`) carries the same `session_id` and
`prompt_id`, and nothing about the tool.

`prompt_id` is not always present: after `/login` (below), Claude Code retried the failed prompt,
and that turn's `UserPromptSubmit`, tool hooks and `Stop` had none (the only prompt, tool and `Stop`
records of the capture without one).

### Other hooks and versions

| Hook                                                                                                              | Claude Code 2.1.331 (Desktop) and the terminal's                                            |
| ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`                                           | fire in both                                                                                |
| `PermissionRequest`, `Notification`                                                                               | fire in both, as above                                                                      |
| `PostToolUseFailure`                                                                                              | fired once (Desktop, a failing `ls`), with `error`, `is_interrupt: false` and `duration_ms` |
| `StopFailure`                                                                                                     | fired once, terminal: `error: "authentication_failed"`, 44 ms after the prompt; no `Stop`   |
| `SessionEnd`                                                                                                      | fires in both, for every kind of end (ING-P1)                                               |
| `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`, `SubagentStart`, `SubagentStop` | not installed: unknown                                                                      |

The terminal session started logged out: its first prompt fired `UserPromptSubmit` and then
`StopFailure` (`authentication_failed`); `/login` fired `Notification` (`auth_success`) and then a
`UserPromptSubmit` whose prompt is `/login` (fixture `cli-login-failure`).

Fields worth noting for HKH-2's allowlist: tool hooks, `Stop` and `PermissionRequest` carry
`effort: { level }` (`high`, `xhigh`); `Stop` carries `background_tasks` and `session_crons`
(both arrays, empty unless something runs); MCP tool hooks carry `mcp_server: { name, source }`;
`SessionStart` with `source: "resume"` carries `session_title`, `context_tokens`,
`estimated_cache_write_usd`, `prompt_cache_likely_expired` and `seconds_since_last_response`; the
terminal's `SessionStart` (`startup`) carries `model`.

## Answer

**Partly.** Both hooks fire in Desktop and in the terminal, in the same order:
`PermissionRequest` right after `PreToolUse` on every prompt, then `Notification`
(`permission_prompt`) exactly 6 seconds later if, and only if, the prompt is still open. They
describe one prompt and are tied by `session_id` and `prompt_id`; `PermissionRequest` is tied to its
`PreToolUse` by `session_id`, `prompt_id`, `tool_name` and a byte-identical `tool_input` (no
`tool_use_id`, no agent fields in a main-agent call). Allow is visible as the tool's `Post*` hook;
Deny, Esc and Desktop's Stop button fire nothing, so the only later signal is the next prompt. Not
answered: the seven hooks that were not installed, `AskUserQuestion` (A6, most likely not run) and
`/compact` with the `compact` source (A7, not run). They need a second capture with those hooks
added by hand: HKH-P1b ([#189](https://github.com/atlowChemi/nakama/issues/189)).

**Proposed dedup key (Q4).** One permission attention per tool call, keyed by the `tool_use_id` of
the `PreToolUse` it matches:

1. The helper adds a digest of the raw `tool_input` bytes (for example the first 16 bytes of a
   SHA-256, hex) to `tool.started` and to the permission `attention.requested`, next to `prompt_id`
   and the tool name. It never forwards the input itself.
2. The backend matches a `PermissionRequest` to the newest open tool call of the session with the
   same `prompt_id` (or none, when both lack it), tool name and digest, and keys the attention by
   that call's `tool_use_id`. With no match, the key is the session and `prompt_id`.
3. The match works from both sides, in either arrival order, like the host links in
   `store/links.rs`. `PreToolUse` is installed async and `PermissionRequest` is waited for (Q34), so
   the attention can reach the backend before its `tool.started`. A later `tool.started` with the
   same session, `prompt_id`, tool name and digest re-keys the open attention to its
   `tool_use_id`; only a `PreToolUse` that never arrives leaves the fallback key.
4. `Notification` (`permission_prompt`) never opens a second attention: it updates the session's
   open permission attention with the same `prompt_id` ("still waiting after 6 s"), and opens one
   keyed by session and `prompt_id` only when there is none (its `PermissionRequest` was lost).
5. The attention closes on that call's `tool.finished`, the next `turn.started`, a turn end or a
   session event. Deny and Esc leave it open until then (Q7).

## Consequences

- **HKH-3:** builds the dedup and matching above (plan updated); the permission fixtures here are
  its golden inputs. `Notification` `idle_prompt` and `auth_success` stay unmapped. The
  `AskUserQuestion`, `Elicitation` and `PostToolBatch` parts wait for HKH-P1b.
- **Q4** gains the observed fields and the key above. **Q7** gains what an interrupt fires
  (nothing). What was seen matches ING-1's rule 1 (an attention is scoped to its tool call). Rule 2
  (one attention at a time) was not tested: no two prompts were open at once, and parallel calls
  were not run; HKH-P1b covers it.
- **HKH-P1b** ([#189](https://github.com/atlowChemi/nakama/issues/189), new): the second capture.
  **HKH-6** and **INS-8** now wait for it (`PreCompact`, `PostCompact`, `SubagentStart`,
  `SubagentStop` and the other untested hooks).
  INS-8 also learns that Desktop runs its own Claude Code (2.1.331 here) beside the terminal's
  (spec question Q45).
- **HKH-2:** `PostToolUse` of a background command returns at once; a `tool.finished` then does
  not mean the command finished. `Stop`'s `background_tasks` is the only sign that it still runs.
