# PRD 04: Claude Code hook helper

## Goal

A small helper binary, run by Claude Code as a command hook, turns each hook payload into a schema
event with only the fields Nakama needs, adds the agent's PID and inbox socket path, and forwards it
to Nakama. It never slows down or breaks a session, whether or not Nakama is running.

## User stories

- As a developer, my Claude Code sessions in any terminal, IDE or Claude Desktop report their status
  to Nakama without me changing how I start them.
- As a developer, I trust that tool output, file diffs and full prompts never leave the session.
- As a developer, my sessions behave exactly the same when Nakama is closed or uninstalled.
- As a Claude Desktop user, a question Desktop asks at the end of a turn shows as Needs you, with its
  options.

## Functional requirements

### Behaviour

- **FR-1** The helper is one binary named `nakama`; hook mode is `nakama hook <HookName>`, reading the
  hook payload from stdin.
- **FR-2** It reads only the fields it needs (allowlist). It never forwards tool output, file diffs,
  or full prompts. Previews are truncated to the schema's limits.
- **FR-3** It always exits 0, and every step has a hard time budget: reading stdin, connecting,
  writing, and a watchdog that ends the run whatever is still going. The budgets follow whether
  Claude Code waits for the hook, by the same rule the installer uses to write it `async` (spec
  questions Q33 and Q34; `nakama_schema::hooks`):
  - Hooks Claude Code waits for (`Stop`, `StopFailure`, `SessionEnd`, `PermissionRequest`) and
    unknown hook names: 150 ms stdin, 100 ms connect, 100 ms write, 400 ms watchdog. The helper
    exits within a few hundred milliseconds in every case: socket missing, connection refused,
    Nakama slow, malformed stdin. The one exception is `PermissionRequest`, which waits for a
    decision until the user answers, in Nakama or in the session, or Claude Code's hook timeout
    ends it (one day, set by Nakama's entry); it has no limit of Nakama's own (PRD 09 FR-1; spec
    questions Q2 and Q82).
  - Hooks installed `async` (Claude Code does not wait for them): 5 s stdin, 500 ms connect,
    500 ms write, 7.5 s watchdog. A multi-MiB payload, or a burst of hook runs past the socket's
    accept backlog, never loses the event, and a stuck caller or app still never leaves a helper
    running. The accepted risk (Q33): if a Claude Code version runs an async-installed hook
    synchronously, that hook can take up to 800 ms longer when Nakama is down or saturated.
  - A connect refused while the socket file exists is retried with a short, growing backoff inside
    the connect budget: macOS refuses connects while 128 wait to be accepted, so a burst of hook
    runs can be refused by a live app. A missing socket (Nakama is not running) and every other
    error fail at once.
- **FR-4** It writes nothing to stdout or stderr in normal operation. (stdout from some hooks, such
  as `SessionStart` and `UserPromptSubmit`, is added to Claude's context.) The one deliberate
  exception, the `SessionStart` context line, belongs to PRD 14; permission decisions belong to
  PRD 09. `PermissionRequest` always prints the neutral `{}` when it has no decision, never empty
  output, since permission hooks may fail closed on empty stdout (RPL-P1 confirms).
- **FR-5** The agent PID is the helper's parent PID. This holds because the installer's guard `exec`s
  the helper (PRD 05), making Claude Code the direct parent.
- **FR-5a** On every event it captures `CLAUDE_PROJECT_DIR` from its environment as the session's
  project folder. Claude Code sets it for hook commands to the project root the session started in,
  and it stays there after `cd` or entering a worktree, while the payload's `cwd` follows the
  shell. Home groups sessions by the project folder (PRD 07 FR-5).
- **FR-5b** On every event it captures `CLAUDE_CODE_HOST_SESSION_ID` and `CLAUDE_CODE_SESSION_NAME`
  from its environment as the host session id and host title. Claude Desktop sets both for every
  Claude Code process it starts: its own session id (`local_<uuid>`) and its title for the
  session, generated or edited, as it stood when the process started. An empty value reads as
  unset, and the title is trimmed and cut to 200 characters. Home shows the host title for a
  session nobody named (PRD 07 FR-5d). Processes started from a session's shell inherit
  `CLAUDE_CODE_HOST_SESSION_ID`; the helper cannot tell, so it forwards `SessionStart`'s `source`
  on `session.started` and the backend sorts nested sessions out (PRD 03 FR-13b).
- **FR-6** On every event it captures `CLAUDE_CODE_MESSAGING_SOCKET` from its environment as the
  session's inbox socket path. It never reads or forwards `CLAUDE_CODE_MESSAGING_TOKEN`.

### Hook mapping

| Claude Code hook                                          | Event                                                | Status effect                               |
| --------------------------------------------------------- | ---------------------------------------------------- | ------------------------------------------- |
| `SessionStart`                                            | `session.started` (title if set)                     | Idle                                        |
| `UserPromptSubmit`                                        | `turn.started` (prompt preview, `session_title`)     | Working                                     |
| `PreToolUse`                                              | `tool.started` (tool, one-line summary)              | Working                                     |
| `PreToolUse` for `AskUserQuestion`                        | `attention.requested` (question, options)            | Needs you                                   |
| `PostToolUse`, `PostToolUseFailure`                       | `tool.finished` (session started, FR-9a)             | Working                                     |
| `PermissionRequest`, `Notification` (`permission_prompt`) | `attention.requested` (permission; held message Q86) | Needs you                                   |
| `Stop`                                                    | `turn.finished` (`last_assistant_message` preview)   | Idle, or Needs you after a Desktop question |
| `StopFailure`                                             | `turn.failed`                                        | Idle with error                             |
| `SessionEnd`                                              | `session.ended`                                      | Ended                                       |

Additional hooks, not in the spec's table, that prior art ([Orca](../prior-art.md)) registers for
good reasons. Each is confirmed by the HKH-P1 probe before it is mapped:

| Claude Code hook                   | Event                                                  | Why                                                                                                                                  |
| ---------------------------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| `Elicitation`, `ElicitationResult` | `attention.requested` (question), `attention.resolved` | An MCP server's dialog blocks on the user: another Needs you source. Not from Claude Desktop, which declines every form itself (Q47) |
| `PostToolBatch`                    | not mapped                                             | The only calls it settles alone are ones a rule refused, which never asked (HKH-P1b, spec Q7)                                        |
| `PreCompact`, `PostCompact`        | not mapped                                             | A compaction never changes turn state: a manual `/compact` opens no turn, an automatic one runs mid-turn (HKH-P1b)                   |
| `SubagentStart`, `SubagentStop`    | `session.updated` (running sub-agents)                 | Shows background work and keeps sub-agent activity from looking like the main turn                                                   |

- **FR-7** Fields carried where present: `session_id`, `cwd`, `transcript_path`, `session_title`,
  `permission_mode`, `effort`, `prompt_id`. `session_title` is the session's custom title only
  (`--name`, `/rename`): Claude Code never sends the title it generates, so an unnamed session has
  none. Home titles it by Claude Desktop's title (FR-5b) when it runs in Desktop, else by its
  latest prompt preview. The one-line tool summary is built per tool (for example
  the first line of a Bash command, the file path for Edit and Read); it is one line but not cut to
  a length, since only the two previews are (spec question Q30). `tool.started` also names the
  absolute folders the call works in (spec question Q83): the folder of a file Read, Edit,
  MultiEdit, Write or NotebookEdit touch, the `path` Glob and Grep search, and each absolute
  `cd <folder>` that starts a Bash command or follows `&&`, `;` or a newline. They are read as
  written and never expanded (no `~`, `$VAR` or globs), at most 8 per call, and nothing else of
  the input is sent.
- **FR-8 Desktop questions.** When `PreToolUse` reports Desktop's internal `mcp__ccd_turn__wrap_up`
  with an `ask` and options, the helper sends the question and options so the following `Stop` maps
  to Needs you (question).
- **FR-9 Desktop plans.** When `PreToolUse` reports `mcp__ccd_turn__update_plan`, the helper sends a
  `session.updated` with plan steps and progress: the whole plan for `items`, or a change to its
  progress for `advance`, `done` and `start`, which the backend applies to the newest plan.
- **FR-9a Desktop child sessions.** When `PostToolUse` reports Desktop's
  `mcp__ccd_session__start_session` or `mcp__ccd_session__hand_off_to_session`, the helper adds to
  its `tool.finished` the session it started and the title from `tool_input.title`. The session is
  read only from Desktop's sentence for a started session, `Started session "<title>"
  (session_id: local_<uuid>, name: …). …` (as a string, or in `text` content blocks, bare or
  under `content`): the text must begin with `Started session "`, and the id is taken only from
  the parenthesis right after the echoed title, found by matching the call's full
  `tool_input.title`, so neither a title nor the session's `name` containing `session_id: …` can
  supply or hide it. When the echo does not match the title, only a sentence with a single
  `" (session_id: ` is read. The id is a canonical `local_<uuid>` followed by
  `,` or `)`. Nothing else of the call is read: its prompt, background and the rest of its output
  are skipped while parsing. A failed call (`PostToolUseFailure`), an error result (`isError` or
  `is_error` true), a proposal (`Proposed "…" (task_id: …)`), a response naming no session or
  several, and every other tool add nothing. `hand_off_to_session`'s response was not recorded;
  it is assumed to use the same sentence. Nakama's tool hooks have no `matcher`, so they fire for MCP tools
  too. Sessions forked from Desktop's own interface make no such call and are not linked.
- **FR-10** FR-5b, FR-8, FR-9 and FR-9a live in one isolated module, since they use undocumented Desktop
  internals. If the documented `Notification` type `agent_needs_input` covers the same moment (probe),
  it is used instead and the module becomes optional enrichment.
- **FR-11** `PermissionRequest` and `Notification` (`permission_prompt`) can describe the same
  moment. Both carry enough to let the backend treat them as one attention (dedup key per spec
  question Q4). `PermissionRequest` carries no `tool_use_id`, so it is matched to the open
  `PreToolUse` with the same prompt id, agent id, tool name and input digest (a digest of the
  input's exact text, never the input); open tool calls are capped (interrupted calls never
  resolve). `Notification` carries only the prompt id, and joins the newest request of its prompt.

### Tools and environment (spec question Q28)

- **FR-12** Every process that runs the hook is reported; nothing is skipped. Each event carries the
  **tool** that ran it, so the UI can say what it is (spec question Q28).
- **FR-13** Tool detection: Claude Code itself; Claude Code background jobs and daemon workers
  (`CLAUDE_JOB_DIR` set), reported as background work of their dispatching session where it can be
  identified; and other agents that import `~/.claude/settings.json` hooks (for example Devin, Cursor
  and Grok CLIs), recognized by their environment markers and reported under their own name. An
  unrecognized importer is reported as "unknown tool" with its process name, never as Claude Code.
- **FR-14** The inbox socket path is only trusted when it belongs to the hook's own session (for
  example by checking the socket's owning PID against the agent PID), because child processes
  inherit `CLAUDE_CODE_MESSAGING_SOCKET` from a parent session.
- **FR-15** If `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` (or similar) removes variables the helper needs, the
  event is still forwarded without them, and the session shows messaging as unavailable.

## Acceptance criteria

- **AC-1** Golden tests: for each hook in the mapping table, a fixture payload produces the expected
  event (fixtures sanitized from the validation probe).
- **AC-2** A `PostToolUse` fixture with 1 MB of command output produces an event under 4 KB that
  contains none of the output.
- **AC-3** With no socket present, the helper exits 0 in under 50 ms. With a socket that accepts but
  never reads, it exits 0 within its timeout budget (under 500 ms).
- **AC-4** stdout and stderr are empty for every fixture except `PermissionRequest`, whose stdout is
  exactly `{}`, on every path including a missing socket and malformed stdin.
- **AC-5** The forwarded PID equals the PID of the process that ran the guard command (checked in an
  integration test that runs the guard through `sh -c` and inspects the result).
- **AC-6** A `wrap_up` fixture followed by a `Stop` fixture yields Needs you (question) with the
  fixture's options in the backend; an `update_plan` fixture yields plan progress.
- **AC-7** A test fails if any forwarded event contains a field outside the allowlist.
- **AC-8** The host session variables are forwarded when set and left out when empty or unset. A
  start tool's `PostToolUse`, in each response form, forwards the started session's id and title
  and nothing else of its input or output; a failed call, an error result, a proposal, another
  tool and a response with no id forward none, and a title containing `session_id: …` never
  changes the id forwarded.

## Out of scope

- Holding `PermissionRequest` to return a decision (PRD 09).
- The status line forwarder (PRD 10), MCP server mode (PRD 12).
- Writing the hook configuration (PRD 05).

## Dependencies

- PRD 02 (event types, framing), PRD 03 (a backend to receive events, for integration tests).

## Untested assumptions it depends on

- **Permission events in Desktop:** the probed sessions ran in `auto` mode and raised none; repeat in
  a session using the default permission mode.
- **`agent_needs_input`:** does this notification fire at the same moment as Desktop's `wrap_up`
  question? If so, it replaces the internal tool.
- Not in the spec's list: which of the additional hooks above fire, in which Claude Code versions,
  and with which fields (covered by HKH-P1).

## Open questions

- Q4 (deduplicating permission attention from two hooks), Q28 (inherited environment and other
  agents that import Claude Code hooks).
