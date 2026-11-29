# INS-P1: merging Nakama's entries into a real Claude Code config

- **Date and versions:** 2026-11-29. macOS 26.4.1 on Apple Silicon, Claude Code 2.1.322 (native
  install), `$SHELL` zsh. Rust 1.98.0 with `jsonc-parser` 0.34.0 and `serde_json` 1; Python 3.13.
- **Issue:** [#25](https://github.com/atlowChemi/nakama/issues/25)
- **Question:** "On copies of the owner's real `~/.claude/settings.json` and `~/.claude.json`, add
  hook entries, a wrapped status line and an MCP entry with candidate editing approaches, then remove
  them. Check byte-identical restore, how Claude Code reacts to the entries (including whether it
  rewrites the files), and whether a guard script keeps the agent as the helper's parent." The
  write-up "recommends the editing approach (PRD 05 open option) and confirms the guard and tagging
  scheme."

## Setup

**Safety.** The real files were only read, with the owner's permission, and copied into a scratch
directory outside the repository; every edit and every Claude Code run used the copies. SHA-256 of
both real files was recorded before and after each run. `~/.claude/settings.json` kept its hash for
the whole probe. `~/.claude.json` is rewritten all the time by the owner's running sessions, so its
check was a per-key hash diff: across every probe run no key changed (one key, `pluginUsage`,
changed once from the session running the probe). The scratch copies were deleted at the end.
Nothing from the real files is in this repository except the sanitized shapes in the corpus.

**Isolation.** Claude Code resolves both files from `CLAUDE_CONFIG_DIR` when it is set
(`$CLAUDE_CONFIG_DIR/settings.json` and `$CLAUDE_CONFIG_DIR/.claude.json`, otherwise
`~/.claude/settings.json` and `~/.claude.json`). Verified first with `claude mcp list` against an
empty directory: it created `.claude.json` there, reported no MCP servers (the real file has one),
and touched nothing under `~/.claude`. A config directory has its own login, so runs against the
copies were not logged in unless a token was passed (Run 4).

**Scripts** (in [`scripts/`](scripts/), every path an argument, nothing real by default):

- [`config-shape.py`](scripts/config-shape.py) prints a file's formatting traits and key tree
  without values, and writes sanitized copies (`--sanitize` keeps every layout byte; `--skeleton`
  rebuilds a `JSON.stringify` file with placeholders).
- [`json-edit-probe/`](scripts/json-edit-probe/) (Rust, its own Cargo workspace) adds and removes
  Nakama's entries with three approaches and reports byte offsets only, never content:
  `roundtrip`, `add`, `remove`, `stringify`.
- [`claude-isolated-run.sh`](scripts/claude-isolated-run.sh) builds a fake home with the guard
  script, a status line forwarder and a logging helper stub, adds the entries to the copies, runs
  `claude -p` once against them, and logs each hook's parent process chain.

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

| Approach                                                       | Real `settings.json`         | Real `~/.claude.json` | Corpus (settings)                                            |
| -------------------------------------------------------------- | ---------------------------- | --------------------- | ------------------------------------------------------------ |
| **A. Span-guided text splice** (own parser, about 250 lines)   | **identical**                | identical             | **identical on all 10 round-trip files**                     |
| B. CST editor (dprint's `jsonc-parser` 0.34)                   | differs: empty arrays → `[]` | identical             | differs on compact, inline arrays, tabs and CRLF, real shape |
| C. Parse and reserialize (`serde_json`, order and indent kept) | differs: empty arrays → `[]` | identical             | differs on anything not already in its own output format     |

- **Without the marker, nothing is byte-identical** for `settings.json`: four hook events Nakama
  created (`Elicitation`, `ElicitationResult`, `PostToolBatch`, `PostCompact`) stay behind as empty
  arrays, because removal cannot tell a key Nakama created from an empty one the user had. The same
  holds for an empty container Nakama filled: `[]` and `[\n    ]` both become the same text once an
  element is inside.
- **Adding twice** was idempotent for all three approaches.
- **A user edit between Connect and Disconnect** (a hook appended after Nakama's in the same array)
  survived the splice approach exactly: the result was the original plus the user's edit, on the
  real shape, tabs and CRLF, and the user-hooks file.
- **The status line's raw literal matters.** For `escapes-and-unicode.json` (a command with `\u`
  escapes and `\/`), reserializing the unwrapped command changes the bytes; restoring the raw
  literal kept in the marker does not.
- **`~/.claude.json` is easy for any approach** while it stays in `JSON.stringify` form, and the
  splice and reserialize approaches add the entry in that form already (the CST approach writes
  `"args": ["mcp"]` inline, which Claude Code rewrites at its next save).

### How Claude Code reacts

Runs 2 and 3 used the copies with the entries above, not logged in: Claude Code started, fired
`SessionStart`, `UserPromptSubmit`, `StopFailure` (`authentication_failed`) and `SessionEnd`; its
API request failed for lack of credentials, so no prompt reached a model. Run 3 also ran `claude mcp add --scope user` and `claude mcp remove` against the
copy.

- **All 16 hook events in the plan were accepted** by 2.1.322 (the debug log has no settings or
  schema error, only the authentication failure),
  including `Elicitation`, `ElicitationResult`, `PostToolBatch` and `PostCompact`.
- **`settings.json` was not rewritten** on start or exit: byte-identical after each run.
- **`~/.claude.json` is Claude Code's.** A print run that is not logged in did not save it. A config
  save (`mcp add`, `mcp remove`) rewrote the whole file in `JSON.stringify` form, **kept a top-level
  key it does not know** (a sentinel added while the session ran) **but moved it** from first to
  ninth and reordered other top-level keys. Inside `mcpServers`, insertion order was kept and
  Nakama's `nakama` entry passed through both saves unchanged.
- **Concurrent writes.** Claude Code saves `~/.claude.json` under a lock at `~/.claude.json.lock` (a
  directory, the `proper-lockfile` convention, with retries and stale detection) and, when
  contended, re-bases its change on a fresh read of the file (strings in the 2.1.322 binary:
  "saveGlobalConfig fallback under contention: proceeding on the base as-is (fresh disk on a clean
  read…)"). A write by Nakama that takes the same lock and renames atomically is therefore merged,
  not lost.
- **Claude Code keeps its own backups** of the global config (`backups/.claude.json.backup.<ms>`
  in its config directory).
- **Async hooks at exit are cancelled.** The async `StopFailure` hook was registered and cancelled
  35 ms later as the process exited; the stub never got to log it (Run 4 saw the same for `Stop`). The sync `SessionEnd` completed.
  The async `SessionStart` hook ran to the end because the session was still running (spec question
  Q34).
- **Hook output:** for the silent hooks Claude Code logged "Hook output does not start with {,
  treating as plain text". `PermissionRequest` did not fire in these runs; through the guard, the
  stub printed `{}` for it in a manual check.

### Run 4: logged in

Run 4 passed a token minted with `claude setup-token` (the first attempt's token was rejected with a
401, which repeated the cancellation below). Claude Code answered "ok" (Haiku, $0.0014), and fired
`SessionStart`, `UserPromptSubmit`, `Stop` and `SessionEnd`.

- **`Stop` was cancelled too.** As an async hook (exec form) it was "moved to the background", then
  cancelled when the process exited, and the stub never logged it. This is the third cancellation in
  three runs (`StopFailure` twice, `Stop` once); the sync `SessionEnd` completed every time. A lost
  `Stop` leaves the session Working until its next event.
- **A logged-in print run does not save `~/.claude.json` either**: `numStartups` and the project
  entries were unchanged, and the file differed only by the probe's sentinel. A session that does
  save it was observed through `claude mcp add` and `claude mcp remove` (Run 3).
- `settings.json` was byte-identical after the run, and the helper's parent was `claude` for every
  hook, as in Runs 2 and 3.

### Guard script and parent process

The guard script as designed in Q9:

```sh
#!/bin/sh
[ -x '/Applications/Nakama.app/Contents/MacOS/nakama' ] || exit 0
exec '/Applications/Nakama.app/Contents/MacOS/nakama' hook "$@"
```

The helper stub logged its parent chain for each hook form. In every case the helper's parent was
the `claude` process itself:

| Hook form                   | Run                    | Helper's parent |
| --------------------------- | ---------------------- | --------------- |
| shell command line, `async` | `SessionStart`         | `claude`        |
| shell command line, sync    | `UserPromptSubmit`     | `claude`        |
| exec form (`args`), `async` | `SessionStart` (run 3) | `claude`        |
| exec form (`args`), sync    | `SessionEnd`           | `claude`        |

With a shell command line, Claude Code runs `$SHELL -c '<command>'` (zsh here); zsh `exec`s the
single command, the guard `exec`s the helper, so no shell is left in between. With `args`, Claude
Code starts the guard directly. A manual `zsh -c` run and the helper's own test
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
- **The MCP entry** is the key `nakama` whose command ends in the guard path. If a `nakama` server
  exists and is not Nakama's, Connect refuses and writes nothing (`nakama-name-taken.json`).
- **The marker** must hold more than "installed": the keys Nakama created, the original text of any
  empty container it filled, and the status line's raw original. Without them Disconnect cannot be
  byte-identical (above).
- **The single sibling backup** works for `settings.json`. For `~/.claude.json` it is stale within
  minutes, and restoring it would undo Claude Code's own saves (spec question Q36). Both the backup
  and the atomic write must keep the file's mode (`0600` for `~/.claude.json`).

## Answer

**Yes.** Merging into the owner's real config and removing again is byte-identical with a
**span-guided text splice plus the install marker**, which is the editing approach INS-1 should
build. The CST crate and parse-and-reserialize both rewrite formatting they touch (the owner's own
file fails with both). The guard script keeps Claude Code as the helper's direct parent for both
hook forms, async or not, so the helper needs no shell-skipping. The tagging scheme holds, refined to
work per handler. `~/.claude.json` is owned by Claude Code, which rewrites and reorders it; Nakama's
entry survives its saves, and Nakama's writes must take Claude Code's lock.

## Consequences

- **INS-1** (format-preserving JSON editing): build the span-guided splice: a strict JSON parser that
  records byte ranges; insert after the last child (or inside an empty container) using the file's
  indent unit and line ending; remove from the end of the previous sibling (or up to the next one);
  restore an emptied container's interior from the marker. Refuse a file that is not strict JSON. The
  corpus is in [`crates/nakama-core/src/installer/json_edit/fixtures/`](../../crates/nakama-core/src/installer/json_edit/fixtures/)
  with a README of the expectations; the probe crate is a working reference.
- **INS-2:** the marker records created keys, filled-container interiors and the status line's raw
  original; tags match per handler by path suffix; atomic writes and the backup keep the file mode;
  hook commands per Q35.
- **INS-8:** async per Q34; exec form per Q35.
- **MCP-3:** take `~/.claude.json.lock` (mkdir convention) around read, plan and write; expect Claude
  Code to reorder top-level keys; Disconnect removes the `nakama` member structurally.
- **PRD 05 AC-1** for `~/.claude.json` holds when no Claude Code save happens between Connect and
  Disconnect; after one, the right result is the file Claude Code wrote minus Nakama's member, which
  the splice approach produces.
- **New spec questions:** Q34 (async hooks cancelled at exit), Q35 (exec form or shell command line),
  Q36 (backing up and restoring `~/.claude.json`).
- **Not tested:** the status line forwarder in an interactive session (print mode does not run the
  status line), a long interactive session saving `~/.claude.json` while Nakama writes it (the lock
  and re-base were read from the binary, and saves were observed through `claude mcp`), a running
  session picking up hook changes (FR-11), and how Claude Code formats `settings.json` when it does
  write it (for example on a plugin change).
