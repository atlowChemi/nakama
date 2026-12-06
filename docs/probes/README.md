# Probes

A probe is a short experiment that tests an assumption before the feature that depends on it is
built. Each probe is a `kind:probe` issue and ends in one write-up here, named after its task id
(`ING-P1-desktop-liveness.md`).

Throwaway scripts used by a probe go in `scripts/`. Fixtures taken from real sessions must be
stripped of prompts, file paths, repository names and anything private before they are committed;
sanitized capture timelines go in [`fixtures/`](fixtures/README.md).

## Write-up template

```markdown
# <ID>: <question>

- **Date and versions:** macOS, Claude Code, Claude Desktop, OpenCode or Codex versions
- **Question:** the assumption being tested, quoted from the plan
- **Setup:** what was run, where, and how
- **Observations:** what happened, with sanitized logs or payloads
- **Answer:** yes, no, or partly, in one paragraph
- **Consequences:** what changes in which PRD or plan task (and the PR that changes it)
```

## Capturing real hook payloads (debug helper only)

HKH-P1, HKH-P2 and ING-P1 need hook payloads from real Claude Desktop and CLI sessions. A **debug**
build of the helper (`target/debug/nakama`, which `pnpm dev` builds and Connect points the hooks at)
can record them; a release build has no capture code at all (`crates/nakama-helper/src/probe.rs`).

- **On only while `$TMPDIR/nakama-probe/` exists**, as a real directory with mode 0700 owned by
  you. `$TMPDIR` is the per-user temporary folder macOS gives every app
  (`getconf DARWIN_USER_TEMP_DIR`), so Desktop's hooks and a terminal see the same one. With
  `$TMPDIR` unset, nothing is captured.
- **Each hook run writes two files**, `<start µs>-<pid>-<hook>.stdin` (the raw payload, byte for
  byte) and `.json` (the record), both mode 0600. The record holds the hook name, start, stdin-read
  and finish times, the payload's size, the helper's PID and PPID, up to four processes above it
  (PID, parent PID, start time and `ps`'s `comm`, never arguments; `comm` is only `claude` for a
  CLI started by name, so the version comes from `CLAUDE_CODE_EXECPATH`), the names of all
  `CLAUDE*` variables, and the values of a short allowlist of non-secret ones
  (`ENV_VALUE_ALLOWLIST`: entry point, host session id and title, project folder, job folder,
  executable path, Desktop and SDK versions, agent PID, Claude Code session id). Tokens, the
  account's email and UUIDs are recorded by name, never by value.
- **Two steps.** As soon as stdin is read, a first record (`complete: false`) and then the payload
  are written on a thread of their own; after the hook is done, the full record (`complete: true`,
  with the process chain) replaces it if time allows. A helper killed or out of time after reading
  stdin leaves at least the first record (its payload may be missing if the run ended while
  writing it). A run whose stdin never closed leaves a full record with no payload
  (`stdin_file: null`). **A missing record does not prove a hook did not fire**: a helper killed
  before it read stdin leaves nothing.
- **The liveness watcher only watches processes seen in records written after `on`.** Before an
  ING-P1 step that ends a session (Cmd+Q, Ctrl+C, closing a tab), make sure each session involved
  has fired a hook since `on`, for example by sending it a prompt.
- **It cannot change the session.** The payload is copied before parsing and written on its own
  thread; the full record is written after the event is delivered, only while the run is well
  inside its hard deadline. A failed or skipped write changes neither what is sent nor the exit
  code.
- **Keep the helper a capturing build while capturing.** Anything that rebuilds
  `target/debug/nakama` in the checkout the hooks point at from a branch without the capture
  (`cargo test`, `pnpm verify`, `pnpm dev` after switching branches) turns capture off silently.
  `probe-capture.sh status` re-runs the self-test and says so.
- **The captures are private work data.** They hold whole prompts, tool input and output. Keep
  them outside the repository; only sanitized fixtures are committed.

**Extra hooks (HKH-P1b).** A development build started with `NAKAMA_PROBE_EXTRA_HOOKS=1` also
installs `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`,
`SubagentStart` and `SubagentStop` on Connect (sync; the helper maps none of them), so a capture can
record them without editing `settings.json` by hand. A build without the switch leaves them alone
on launch and removes them on Disconnect, or on a Connect after one. Steps:
[HKH-P1b](HKH-P1b-second-capture.md#to-run). [`elicit-mcp.py`](scripts/elicit-mcp.py) is a
standard-library MCP server whose one tool asks the user for input, to make `Elicitation` fire.

Scripts: [`probe-capture.sh`](scripts/probe-capture.sh) `on` / `off` / `status` creates the folder
(and checks the helper captures), starts [`probe-liveness-watch.py`](scripts/probe-liveness-watch.py)
(kqueue `NOTE_EXIT` on each hook's process chain and `CLAUDE_PID`, for ING-P1: exit times only, as
macOS gives no exit status for processes that are not the watcher's children), and on `off` moves
the folder aside to `$TMPDIR/nakama-probe-done-<time>/`. [`probe-summary.py`](scripts/probe-summary.py)
prints counts, timings, field names per hook, `CLAUDE*` variable names, Claude Code versions and
process chains, without payload text; it does print tool names (`tool_name`), which include the
names of MCP servers and connectors, so check its output before sharing it.

## Checking the message line on a new Claude Code version (RPL-3)

Nakama messages a session by posting one JSON line to its inbox socket
(`crates/nakama-core/src/replies/message.rs`). The line format is not in Anthropic's docs, so check
it on each new Claude Code version, in Desktop and the CLI, with
[`message-harness.sh`](scripts/message-harness.sh):

1. Start a session for the purpose in a scratch folder and let it go idle.
2. Get its inbox socket: run `echo $CLAUDE_CODE_MESSAGING_SOCKET` in it (`!` in the CLI), or read
   the session's `inbox_socket` from Nakama. Use a session in the default permission mode: one that
   bypasses permission prompts holds peer messages (RPL-P2).
3. Run `docs/probes/scripts/message-harness.sh SOCKET [TRANSCRIPT]`. It prints the Claude Code
   version that owns the socket, posts a message through the module (the `post-message` example of
   `nakama-core`) asking for a code in upper case, and, given the transcript, waits up to two
   minutes for the message and the reply to show there.

The version works when the message starts a turn and Claude replies with the code. If it does not,
the composer's "Messaging unavailable" path is what users see (PRD 09 FR-13): record the version
and what happened in a spec question.

## M3 probe kit (CNV-P1, RPL-P1, RPL-P2, RPL-P3)

The M3 probes run in one sitting with [`m3probe.py`](scripts/m3probe.py), a standard-library
script, by the steps in [M3-probe-steps.md](M3-probe-steps.md). Unlike the captures above, it
needs no Nakama build and installs nothing in `~/.claude`: terminal sessions run with their own
`CLAUDE_CONFIG_DIR` (and their own login) under `~/nakama-m3-probe`, and Desktop sessions get the
hooks from that folder's project settings. Its hooks record each run, can hold a
`PermissionRequest` and then answer it, and `m3probe.py send` posts a peer message to a probe
session's inbox socket without the token, as Nakama does.

The first run (2026-12-03) is written up in [CNV-P1](CNV-P1-transcripts.md),
[RPL-P1](RPL-P1-permission-hold.md), [RPL-P2](RPL-P2-bypass-messages.md) and
[RPL-P3](RPL-P3-askuserquestion.md). The steps' follow-up rows (P1-8, Q-6 to Q-9) ran on
2026-12-04 as probe [RPL-P4](RPL-P4-askuserquestion-hook.md).

## RPL-P5 kit: replying as the user

[RPL-P5](RPL-P5-reply-as-user.md) asks how a reply from Nakama can reach a session as the user's own
input. [`rpl5probe.py`](scripts/rpl5probe.py) runs throwaway terminal sessions under their own
`CLAUDE_CONFIG_DIR` and posts to their inbox socket with and without the session's messaging token;
[`rpl5-ax.swift`](scripts/rpl5-ax.swift) drives two throwaway Claude Desktop sessions through
Desktop's `claude://code/continue` link and macOS Accessibility, behind a gate that refuses to type
into any other session. The steps and the results are in the write-up.
