# INS-P1: merging Nakama's entries into a real Claude Code config

- **Date and versions:** 2026-11-29. macOS 26.4.1 on Apple Silicon, Claude Code 2.1.322 (native
  install), `$SHELL` zsh. Rust 1.98.0 with `jsonc-parser` 0.34.0 and `serde_json` 1; Python 3.13.
- **Issue:** [#25](https://github.com/atlowChemi/nakama/issues/25)
- **Question:** "On copies of the owner's real `~/.claude/settings.json` and `~/.claude.json`, add
  hook entries, a wrapped status line and an MCP entry with candidate editing approaches, then
  remove them. Check byte-identical restore, how Claude Code reacts to the entries (including
  whether it rewrites the files), and whether a guard script keeps the agent as the helper's
  parent." The write-up "recommends the editing approach (PRD 05 open option) and confirms the guard
  and tagging scheme."

## Setup

**Safety.** The real files were only read, with the owner's permission, and copied into a scratch
directory outside the repository; every edit and every Claude Code run used copies, and each run was
approved by the owner beforehand. `~/.claude/settings.json` had the same SHA-256 at the start and
the end of the probe and around every run. `~/.claude.json` is rewritten all the time by the owner's
running sessions, so its hash cannot stay fixed; it was checked per key instead (a hash of each
top-level value): no run changed any key, and across the whole probe only `pluginUsage` changed,
from the session running the probe. The scratch copies were deleted at the end. Nothing from the
real files is in this repository except the sanitized shapes in the corpus.

**Isolation.** Claude Code resolves both files from `CLAUDE_CONFIG_DIR` when it is set
(`$CLAUDE_CONFIG_DIR/settings.json` and `$CLAUDE_CONFIG_DIR/.claude.json`, otherwise
`~/.claude/settings.json` and `~/.claude.json`). Verified first with `claude mcp list` against an
empty directory: it created `.claude.json` there, reported no MCP servers (the real file has one),
and touched nothing under `~/.claude`. A config directory has its own login, so runs against the
copies were not logged in unless a token was passed. Runs 1 to 4 kept the real `HOME` (only
`CLAUDE_CONFIG_DIR` moved); Runs 5 to 7 also set `HOME` to a fake home in the scratch directory, so
neither Claude Code nor its hook shells could reach the real one, and took the committed sanitized
fixtures as input instead of copies of the real files.

**Runs.**

| Run | Input                                               | `HOME` | Logged in            | What it showed                                                                                  |
| --- | --------------------------------------------------- | ------ | -------------------- | ----------------------------------------------------------------------------------------------- |
| 1   | empty config directory                              | real   | no                   | `CLAUDE_CONFIG_DIR` moves both files                                                            |
| 2   | copies of the real files + Nakama's entries         | real   | no                   | helper's parent per hook form; no rewrite of either file; async `StopFailure` cancelled at exit |
| 3   | same, forms swapped; then `claude mcp add`/`remove` | real   | no                   | exec form + async; how Claude Code saves `~/.claude.json` with a foreign key in it              |
| 4a  | same as 2                                           | real   | token rejected (401) | async `StopFailure` cancelled again                                                             |
| 4   | same as 2                                           | real   | yes (Haiku, $0.0014) | `Stop` fired, async, and was cancelled; a logged-in print run does not save `~/.claude.json`    |
| 5   | sanitized fixtures                                  | fake   | no                   | placeholder values fail validation: **no hook ran**; a migration rewrote `settings.json`        |
| 6   | fixtures with valid values, `autoUpdates: true`     | fake   | no                   | hooks run under the fake home, parent as before; no rewrite; async `StopFailure` cancelled      |
| 7   | same, `autoUpdates: false`                          | fake   | no                   | the migration rewrites `settings.json` (below); hooks run; async `StopFailure` cancelled        |

**Scripts** (in [`scripts/`](scripts/), every path an argument, nothing real by default):

- [`config-shape.py`](scripts/config-shape.py) prints a file's formatting traits and key tree
  without values, and writes sanitized copies (`--sanitize` keeps every layout byte; `--skeleton`
  rebuilds a `JSON.stringify` file with placeholders).
- [`json-edit-probe/`](scripts/json-edit-probe/) (Rust, its own Cargo workspace) adds and removes
  Nakama's entries with three approaches and reports byte offsets only, never content:
  `roundtrip`, `add`, `remove`, `stringify`.
- [`claude-isolated-run.sh`](scripts/claude-isolated-run.sh) builds a fake home with the guard
  script, a status line forwarder and a logging helper stub, adds the entries to the copies, runs
  `claude -p` once against them with that fake home, and logs each hook's parent process chain. It
  refuses any path that resolves into the real `~/.claude` or to the real `~/.claude.json`.

**Nakama's entries used** (PRD 04, PRD 05, PRD 10, Q10):

```jsonc
// ~/.claude/settings.json, one group per hook event, appended to the event's array
{ "hooks": [{ "type": "command", "command": "'<home>/.nakama/bin/nakama-hook' Stop", "async": true }] }
// exec form, no shell (Claude Code 2.1.322 has `args`)
{ "hooks": [{ "type": "command", "command": "<home>/.nakama/bin/nakama-hook", "args": ["Stop"], "async": true }] }
// the status line, wrapped: the original command becomes one single-quoted argument
"command": "'<home>/.nakama/bin/nakama-statusline' '<original command>'"
// ~/.claude.json, in mcpServers, same key order `claude mcp add` writes
"nakama": { "type": "stdio", "command": "<home>/.nakama/bin/nakama-hook", "args": ["mcp"], "env": {} }
```

## Observations

### The real files

| Trait                   | `~/.claude/settings.json`                                                 | `~/.claude.json`                          |
| ----------------------- | ------------------------------------------------------------------------- | ----------------------------------------- |
| Size                    | about 1.3 KB, 65 lines                                                    | about 193 KB, 5,400 lines                 |
| Layout                  | 2 spaces, LF, **no final newline**                                        | exactly `JSON.stringify(config, null, 2)` |
| Unusual                 | 13 hook events, each an **empty array written over two lines** (`[`, `]`) | raw non-ASCII, inline `{}` and `[]`       |
| Nakama-relevant content | a status line command, plugins, marketplaces; no hooks in use             | one user MCP server, project entries      |
| Mode                    | `0644` (plus a `com.apple.provenance` extended attribute)                 | `0600` (it holds account data)            |

The two-line empty arrays are what another tool leaves after removing its own hooks with text
edits; `JSON.stringify` would write `[]`. They are the case that separates the approaches below.

### Editing approaches

Each approach ran the same plan (add, add again, remove) through one trait, on the two real copies
and a 17-file corpus. "Marker" means the remove step gets what the add step recorded: which keys
Nakama created, the original text inside any empty container Nakama filled, and the status line
command's original raw JSON literal (the install marker of PRD 05 FR-6).

| Approach                                                       | Real `settings.json`         | Real `~/.claude.json` | Corpus (settings)                                                     |
| -------------------------------------------------------------- | ---------------------------- | --------------------- | --------------------------------------------------------------------- |
| **A. Span-guided text splice** (own parser, about 250 lines)   | **identical**                | identical             | **identical on all 10 round-trip files**                              |
| B. CST editor (dprint's `jsonc-parser` 0.34)                   | differs: empty arrays → `[]` | identical             | differs on compact, inline arrays, tabs and CRLF, real shape          |
| C. Parse and reserialize (`serde_json`, order and indent kept) | differs: empty arrays → `[]` | identical             | differs on anything not in its own output format, and on `\u` escapes |

- **Without the marker, nothing is byte-identical** for `settings.json`: four hook events Nakama
  created (`Elicitation`, `ElicitationResult`, `PostToolBatch`, `PostCompact`) stay behind as empty
  arrays, because removal cannot tell a key Nakama created from an empty one the user had. The same
  holds for an empty container Nakama filled: `[]` and `[\n    ]` both become the same text once an
  element is inside.
- **Adding twice** was idempotent for all three approaches.
- **A user edit between Connect and Disconnect** (a hook appended after Nakama's in the same array)
  survived the splice approach exactly: the result was the original plus the user's edit, on the
  real shape, tabs and CRLF, and the user-hooks file.
- **The status line's raw literal matters.** `escapes-and-unicode.json` writes its status line
  command with `\u` escapes (`→`, `$`, `é`) and `\/`. Reserializing the unwrapped
  command decodes them and changes the bytes; restoring the raw literal kept in the marker does not.
- **`~/.claude.json` is easy for any approach** while it stays in `JSON.stringify` form, and the
  splice and reserialize approaches add the entry in that form already (the CST approach writes
  `"args": ["mcp"]` inline, which Claude Code rewrites at its next save).
- **After Claude Code reformats `settings.json`** (see the migration below), removing Nakama's group
  from an array that was a two-line empty array puts those two lines back where Claude Code would
  now write `[]`. The file stays valid and nothing else changes.

### How Claude Code reacts

- **All 16 hook events in the plan were accepted** by 2.1.322 when the rest of the file was valid
  (the debug log of Runs 2 to 4 has no settings or schema error, only the authentication failure),
  including `Elicitation`, `ElicitationResult`, `PostToolBatch` and `PostCompact`.
- **An invalid value elsewhere in `settings.json` stopped every hook.** In Run 5 the fixture's
  placeholders failed validation (`tui` and two `extraKnownMarketplaces.*.source.source`); Claude
  Code logged "Using raw settings … due to validation failure" and "Invalid setting skipped without
  dialog", and none of the hooks ran. With valid values (Run 6) the same entries ran under the same
  fake home. Answered in Q40: Nakama marks an integration "not reporting" when a running Claude
  Code sends no events.
- **`settings.json` is not rewritten on start or exit** (Runs 2, 3, 4 and 6: byte-identical).
- **It is rewritten by Claude Code's config migrations.** The fixtures' `migrationVersion` is a
  placeholder `0`, so Claude Code ran its startup migrations (Runs 5 and 7). With `autoUpdates:
  false` in `~/.claude.json`, a migration moved it into `settings.json` as `"env":
  {"DISABLE_AUTOUPDATER": "1"}` and wrote the whole file back as `JSON.stringify(settings, null, 2)`
  plus a final newline: the two-line empty arrays became `[]`, the final newline appeared, and
  **values it considers invalid were dropped** (`effortLevel: "<string>"`). Nakama's 15 handlers and
  the wrapped status line came through unchanged. The write was atomic (temporary file, then rename)
  and kept the file's permissions. On a real machine this happens when a Claude Code update brings a
  migration.
- **`~/.claude.json` is Claude Code's.** A print run, logged in or not, did not save it (Runs 2 and
  4). A config save (`mcp add`, `mcp remove`, Run 3; the migrations, Run 7) rewrote the whole file
  in `JSON.stringify` form, **kept a top-level key it does not know** (a sentinel added while the
  session ran) **but moved it** from first to ninth and reordered other top-level keys. Inside
  `mcpServers`, insertion order was kept and Nakama's `nakama` entry passed through every save
  unchanged.
- **Concurrent writes.** Claude Code saves `~/.claude.json` under a lock at `~/.claude.json.lock` (a
  directory, the `proper-lockfile` convention, with retries and stale detection) and, when
  contended, re-bases its change on a fresh read of the file (strings in the 2.1.322 binary:
  "saveGlobalConfig fallback under contention: proceeding on the base as-is (fresh disk on a clean
  read…)"). A write by Nakama that takes the same lock and renames atomically is therefore merged,
  not lost.
- **Claude Code keeps its own backups** of the global config (`backups/.claude.json.backup.<ms>`
  in its config directory).
- **Async hooks at exit are cancelled.** Every time an async hook fired at the end of a session and
  the log was checked, it was cancelled as the process exited, before the stub could log it: the
  async `StopFailure` in Runs 2, 4a, 6 and 7 (35 ms after it started, in Run 2) and the async `Stop`
  in Run 4. The sync `SessionEnd` completed in every run, and the async `SessionStart` always ran to
  the end because the session was still running. A lost `Stop` leaves the session Working until its
  next event. Answered in Q34: `Stop`, `StopFailure` and `SessionEnd` are installed sync.
- **Hook output:** for the silent hooks Claude Code logged "Hook output does not start with {,
  treating as plain text". `PermissionRequest` did not fire in these runs; through the guard, the
  stub printed `{}` for it in a manual check.

### Guard script and parent process

The guard script as designed in Q9:

```sh
#!/bin/sh
[ -x '/Applications/Nakama.app/Contents/MacOS/nakama' ] || exit 0
exec '/Applications/Nakama.app/Contents/MacOS/nakama' hook "$@"
```

The helper stub logged its parent chain for each hook form. In every case the helper's parent was
the `claude` process itself:

| Hook form                   | Hooks, runs                        | Helper's parent |
| --------------------------- | ---------------------------------- | --------------- |
| shell command line, `async` | `SessionStart` (2, 4)              | `claude`        |
| shell command line, sync    | `UserPromptSubmit` (2, 3, 4, 6, 7) | `claude`        |
| exec form (`args`), `async` | `SessionStart` (3, 6, 7)           | `claude`        |
| exec form (`args`), sync    | `SessionEnd` (2, 3, 4, 6, 7)       | `claude`        |

With a shell command line, Claude Code runs `$SHELL -c '<command>'` (zsh here); zsh `exec`s the
single command, the guard `exec`s the helper, so no shell is left in between. With `args`, Claude
Code starts the guard directly. The result was the same with the real home (Runs 2 to 4) and the
fake one (Runs 6 and 7). A manual `zsh -c` run and the helper's own test
(`pid_is_the_process_that_ran_the_guard`, with `sh -c`) agree. The guard exits 0 silently when the
helper is missing.

### Tagging, backup and marker

- **Tagging works per handler, not per group.** A group whose every handler is Nakama's is removed
  whole. A Nakama handler the user moved into their own group (`mixed-group.json`) is removed alone,
  and Connect does not add a second one for that event. A handler is Nakama's when its command's
  first word (shell form) or its `command` (exec form) ends in `/.nakama/bin/nakama-hook`; matching
  the suffix, not the full path, also finds entries left by an old home or app path, which repair
  replaces (`stale-nakama-path.json`).
- **The status line** is Nakama's when its command's first word ends in
  `/.nakama/bin/nakama-statusline`. Disconnect puts back the original raw literal from the marker,
  and falls back to unquoting the second word if the marker is missing.
- **The MCP entry** is the key `nakama` whose command ends in the guard path. When a server named
  `nakama` exists and is not Nakama's, Connect refuses and writes nothing for the MCP target
  (`nakama-name-taken.json`; answered in Q39).
- **The marker** must hold more than "installed": the keys Nakama created, the original text of any
  empty container it filled, and the status line's raw original. Without them Disconnect cannot be
  byte-identical (above).
- **The single sibling backup** works for `settings.json`. For `~/.claude.json` it is stale within
  minutes, and restoring it would undo Claude Code's own saves; per Q36 it is backed up but not
  offered for restore. Both the backup
  and the atomic write must keep the file's mode (`0600` for `~/.claude.json`).

## Answer

**Yes.** Merging into the owner's real config and removing again is byte-identical with a
**span-guided text splice plus the install marker**, which is the editing approach INS-1 should
build. The CST crate and parse-and-reserialize both rewrite formatting they touch (the owner's own
file fails with both). The guard script keeps Claude Code as the helper's direct parent for both
hook forms, async or not, so the helper needs no shell-skipping. The tagging scheme holds, refined
to work per handler. Claude Code rewrites `~/.claude.json` often and `settings.json` during
migrations, in `JSON.stringify` form; Nakama's entries survive both, and Nakama's writes to
`~/.claude.json` must take Claude Code's lock.

## Consequences

- **INS-1** (format-preserving JSON editing): build the span-guided splice: a JSON parser that
  records byte ranges; insert after the last child (or inside an empty container) using the file's
  indent unit and line ending; remove from the end of the previous sibling (or up to the next one);
  restore an emptied container's interior from the marker. Claude Code's files must be strict JSON
  and Connect refuses one that is not; JSONC is accepted for OpenCode's config only (Q37). The
  corpus is in
  [`crates/nakama-core/src/installer/json_edit/fixtures/`](../../crates/nakama-core/src/installer/json_edit/fixtures/)
  with a README of the expectations; the probe crate is a working reference.
- **INS-2:** the marker records created keys, filled-container interiors and the status line's raw
  original; tags match per handler by path suffix; atomic writes and the backup keep the file mode;
  hook commands per Q35.
- **INS-4:** Claude Code's validation can silently stop every hook; the integration shows "not
  reporting" when a running Claude Code sends no events (Q40).
- **INS-8:** async per Q34; exec form per Q35.
- **MCP-3:** take `~/.claude.json.lock` (mkdir convention) around read, plan and write; expect
  Claude Code to reorder top-level keys; Disconnect removes the `nakama` member structurally; a
  `nakama` name that is taken per Q39.
- **PRD 05 AC-1** holds as written while Claude Code does not write the file between Connect and
  Disconnect. Both files can be rewritten by Claude Code in between, after which byte-identity with
  the original is impossible. Per Q38, Disconnect then yields the file as Claude Code last wrote
  it with only Nakama's entries removed.
- **Spec questions raised and answered (2026-11-29, each as proposed):** Q34 (async hooks
  cancelled at exit), Q35 (exec form or shell command line), Q36 (backing up and restoring
  `~/.claude.json`), Q37 (files that are not strict JSON), Q38 (AC-1 when Claude Code rewrites a
  file), Q39 (an MCP server named `nakama` that is not Nakama's), Q40 (an invalid setting stops
  every hook).
- **Not tested:** the status line forwarder in an interactive session (print mode does not run the
  status line), a long interactive session saving `~/.claude.json` while Nakama writes it (the lock
  and re-base were read from the binary, and saves were observed through `claude mcp` and the
  migrations), a running session picking up hook changes (FR-11), whether other writes of
  `settings.json` (for example a plugin change) use the same `JSON.stringify` form as the migration,
  and which invalid values stop the hooks (only the two in Run 5 were seen).
