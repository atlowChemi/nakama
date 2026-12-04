# Probe fixtures

Sanitized timelines from the hook captures behind [HKH-P1](../HKH-P1-permission-events.md),
[HKH-P2](../HKH-P2-agent-needs-input.md), [ING-P1](../ING-P1-desktop-liveness.md) (`hkh-p1/`,
`hkh-p2/`, `ing-p1/`), [HKH-P1b](../HKH-P1b-second-capture.md) (`hkh-p1b/`), and the M3 probes
[CNV-P1](../CNV-P1-transcripts.md), [RPL-P1](../RPL-P1-permission-hold.md),
[RPL-P2](../RPL-P2-bypass-messages.md), [RPL-P3](../RPL-P3-askuserquestion.md) and
[RPL-P4](../RPL-P4-askuserquestion-hook.md) (`cnv-p1/`, `rpl-p1/`, `rpl-p2/`, `rpl-p3/`,
`rpl-p4/`). One JSON Lines file per scenario, in time order:

- **First line:** `{"scenario": "<probe>/<name>", "note": "<what the owner did>"}`.
- **A hook run:** `t_ms` (milliseconds from the scenario's first hook), `hook`, `session` (the
  label the write-ups use), `entrypoint` (`CLAUDE_CODE_ENTRYPOINT`), `host_session_id`
  (`CLAUDE_CODE_HOST_SESSION_ID`, Desktop only), `agent_pid` (the hook's parent process, as `P<n>`),
  and `payload`, the hook's stdin.
- **M3 additions:** hook runs also have `hook_ms`, how long the hook ran (absent for a hook Claude
  Code killed). Lines with `probe` are the M3 kit's own records: `hold-start`, `hold-answered`
  (with `printed`, the exact output) and `hold-signal` for a held `PermissionRequest`, with `at_s`
  from the hold's start; `inbox-sent` for a message the kit posted (`text`, `target_mode`, and
  `reply`, what the socket sent back).
  Prompts, commands and probe messages that the [M3 steps](../M3-probe-steps.md) give word for word
  are kept, since they are generic; everything else is a placeholder as below. In `rpl-p4/`, the
  probe's own `AskUserQuestion` question and option texts are kept too, so the printed
  `updatedInput` can be compared with the call's `tool_input`, and `transcript-results.jsonl`
  holds the `tool_result` line of each answered or denied question.
- **A process exit:** `t_ms`, `liveness: "NOTE_EXIT"`, `process` (an agent `P<n>`, the
  `disclaimer` wrapping it, `Claude.app` or `shell`).

Sanitized: prompts, commands, file names and contents, paths, titles, recaps, questions, button
labels, assistant messages and every id are generic placeholders, consistent across files (the same
session or tool call keeps its placeholder). Kept as captured: field names and their order, value
types, enum values, numbers, Claude Code's notification messages, and Desktop's fixed tool-response
texts. A prompt placeholder that names a command (`Run touch example-1.txt in the shell`) stands for
a prompt that asked for that command.

**Transcript samples.** `cnv-p1/cli-transcript-lines.jsonl` and
`cnv-p1/desktop-transcript-lines.jsonl` hold one sanitized transcript line per kind, after the
usual first line: `kind` (the line's `type` with its subtype, content blocks and the flags that
matter), `count` (how many such lines the probe sessions wrote), `keys` (every key seen on that
kind) and `line`. In `line`, all text is a placeholder in angle brackets, large records the view
skips are `<omitted>`, and lists are cut to two items. Ids, paths and process ids use the same
placeholders as the hook timelines.

These are not golden tests. HKH-3, HKH-4 and HKH-6 copy the payloads they need into
`crates/nakama-helper/tests/fixtures/claude-code/`, one hook per file.
