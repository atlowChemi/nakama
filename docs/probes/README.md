# Probes

A probe is a short experiment that tests an assumption before the feature that depends on it is
built. Each probe is a `kind:probe` issue and ends in one write-up here, named after its task id
(`ING-P1-desktop-liveness.md`).

Throwaway scripts used by a probe go in `scripts/`. Fixtures taken from real sessions must be
stripped of prompts, file paths, repository names and anything private before they are committed.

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

- **On only while `$TMPDIR/nakama-probe/` exists**, as a real directory with mode 0700. `$TMPDIR`
  is the per-user temporary folder macOS gives every app (`getconf DARWIN_USER_TEMP_DIR`), so
  Desktop's hooks and a terminal see the same one. With `$TMPDIR` unset, nothing is captured.
- **Each hook run writes one file**, `<start µs>-<pid>-<hook>.json`, mode 0600: the hook name, the
  raw stdin payload, start, stdin-read and finish times, the helper's PID and PPID, the process
  chain above it (PID, parent PID, start time and executable path, from `ps`, never arguments), the
  names of all `CLAUDE*` variables, and the values of `CLAUDE_CODE_ENTRYPOINT`,
  `CLAUDE_CODE_HOST_SESSION_ID`, `CLAUDE_PROJECT_DIR`, `CLAUDE_CODE_SESSION_NAME` and
  `CLAUDE_JOB_DIR` only. Tokens are recorded by name, never by value.
- **It cannot change the session.** The payload is copied before parsing; the file is written
  after the event is delivered, only while the run is well inside its hard deadline. A failed or
  skipped write changes neither what is sent nor the exit code.
- **The captures are private work data.** They hold whole prompts, tool input and output. Keep
  them outside the repository; only sanitized fixtures are committed.

Scripts: [`probe-capture.sh`](scripts/probe-capture.sh) `on` / `off` / `status` creates the folder
(and checks the helper captures), starts [`probe-liveness-watch.py`](scripts/probe-liveness-watch.py)
(kqueue `NOTE_EXIT` on each hook's process chain, for ING-P1), and on `off` moves the folder aside
to `$TMPDIR/nakama-probe-done-<time>/`. [`probe-summary.py`](scripts/probe-summary.py) prints
counts, timings, field names per hook, `CLAUDE*` variable names and process chains, without
payload text.
