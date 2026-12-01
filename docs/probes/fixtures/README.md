# Probe fixtures

Sanitized timelines from the hook captures behind [HKH-P1](../HKH-P1-permission-events.md),
[HKH-P2](../HKH-P2-agent-needs-input.md), [ING-P1](../ING-P1-desktop-liveness.md) (`hkh-p1/`,
`hkh-p2/`, `ing-p1/`) and [HKH-P1b](../HKH-P1b-second-capture.md) (`hkh-p1b/`). One JSON Lines
file per scenario, in time order:

- **First line:** `{"scenario": "<probe>/<name>", "note": "<what the owner did>"}`.
- **A hook run:** `t_ms` (milliseconds from the scenario's first hook), `hook`, `session` (the
  label the write-ups use), `entrypoint` (`CLAUDE_CODE_ENTRYPOINT`), `host_session_id`
  (`CLAUDE_CODE_HOST_SESSION_ID`, Desktop only), `agent_pid` (the hook's parent process, as `P<n>`),
  and `payload`, the hook's stdin.
- **A process exit:** `t_ms`, `liveness: "NOTE_EXIT"`, `process` (an agent `P<n>`, the
  `disclaimer` wrapping it, `Claude.app` or `shell`).

Sanitized: prompts, commands, file names and contents, paths, titles, recaps, questions, button
labels, assistant messages and every id are generic placeholders, consistent across files (the same
session or tool call keeps its placeholder). Kept as captured: field names and their order, value
types, enum values, numbers, Claude Code's notification messages, and Desktop's fixed tool-response
texts. A prompt placeholder that names a command (`Run touch example-1.txt in the shell`) stands for
a prompt that asked for that command.

These are not golden tests. HKH-3, HKH-4 and HKH-6 copy the payloads they need into
`crates/nakama-helper/tests/fixtures/claude-code/`, one hook per file.
