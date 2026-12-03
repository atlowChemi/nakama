# PRD 05: Installer and onboarding

## Goal

Connecting an integration is one click, and it is safe. Nakama detects installed tools, shows the
exact change it will make to every file, merges only its own entries, backs up every file, and can
remove exactly what it added. It keeps its entries working when the app moves or updates, and it says
so plainly when managed settings block it.

## User stories

- As a developer on first launch, I see which of my tools Nakama found (Claude Code, OpenCode, Codex,
  the GitHub CLI) and connect each with one click.
- As a developer, I review a diff of every file Nakama will change, and nothing is written until I
  confirm.
- As a developer, my existing hooks, status line and MCP servers are untouched, byte for byte.
- As a developer, Disconnect removes exactly the lines Nakama added and nothing else.
- As a developer who deleted the app, my sessions keep working.
- As a developer in a managed environment, Nakama tells me when policy blocks user hooks instead of
  failing silently.
- As a developer, Settings shows each integration's health and lets me disconnect it.

## Functional requirements

### Installer rules (spec: Installer rules)

- **FR-1 Preview.** Every change is shown as a diff per file and applied only on confirmation. If a
  file changed between preview and confirm, the preview is rebuilt.
- **FR-2 Merge, never replace.** Only Nakama's own entries are added, changed or removed. Every other
  byte of the file is preserved (formatting, key order, comments where the format allows them).
- **FR-3 Backup.** Before every write, including repairs, the file is copied to a single sibling
  backup (for example `settings.json.nakama-backup`), as designed (spec question Q9). Each write
  replaces the previous backup, so it always holds the file as it was just before Nakama's last
  write. The backup can be restored from Settings.
- **FR-4 Tagging.** Every entry Nakama adds is recognizable as Nakama's by its command, so Disconnect
  removes exactly those: hook commands point at Nakama's guard script, the status line command is
  Nakama's forwarder wrapping the original command, and the MCP server entry is named `nakama`.
- **FR-5 Guard.** Hooks run a small guard script that Nakama installs at
  `~/.nakama/bin/nakama-hook`. If the app is missing it exits 0 quietly; otherwise it `exec`s the helper, so the
  agent process stays the helper's parent (PRD 04, FR-5).
- **FR-6 Verify and repair.** On every launch, Nakama checks its entries and the guard script are
  present and point at the current app path, and repairs them (with a backup) if the app moved or
  updated. Repairs that change a file are listed in Settings. Repair never re-adds an entry the user
  removed on purpose: Nakama records what it installed (an install marker per target), so a missing
  entry with a marker present is treated as "removed by the user", shown in Settings, and only
  restored by Connect. The marker is one JSON file per target in the support directory
  (`installer/<target>.json`, mode 0600); it also holds what Disconnect needs to undo the edits
  byte for byte (INS-P1).
- **FR-7 Managed settings.** Nakama reads managed settings and reports `allowManagedHooksOnly` and
  `disableAllHooks` (and the user-level `disableAllHooks`) as a clear, blocking message on the
  integration, instead of connecting.
- **FR-8 Atomic writes.** Files are written atomically (temporary file, then rename) so a crash never
  leaves a half-written config.

### Integration targets

- **FR-9** Each integration is made of targets that can detect, plan edits, render a diff, apply,
  verify, repair and disconnect. One Connect action applies all targets of an integration together,
  in one review. For Claude Code, as designed:
  - `~/.claude/settings.json`: hook entries for every hook in PRD 04's table, and the status line
    command wrapped by Nakama's forwarder (the wrapping is PRD 10's target; until it lands, Connect
    omits it).
  - The guard script (a new file).
  - `~/.claude.json`: the `nakama` MCP server entry (PRD 12's target; omitted until it lands).
- **FR-10** This PRD delivers the framework, the review screen, the guard script and the hooks
  target. PRD 10 adds the status line target, PRD 11 the OpenCode plugin target, PRD 12 the MCP
  targets.
- **FR-11** Running sessions pick up hook changes without restart, so the UI never asks for one.
- **FR-11a Version-aware plan.** The hooks target reads the installed Claude Code version and installs
  only the hooks that version supports (and delivers reliably, per the probes), retiring entries for
  hooks an older version rejects. If the version cannot be read, it changes nothing that was installed
  for a known version. Hooks that never return a decision are installed as `async` where Claude Code
  supports it, so they never sit on the critical path (for example `UserPromptSubmit`, which can hold
  the model request).

### Review screen ("Connect Claude Code" in the design)

- **FR-12** Header with the integration name, "Nothing is written until you confirm", and a total
  ("3 files · +15 −1").
- **FR-13** A list of changed files, each with its path, what it is for ("Hooks, status line", "New
  file", "MCP server") and its added and removed line counts. Selecting one shows its diff.
- **FR-14** The diff shows old and new line numbers, added and removed lines, unchanged lines folded
  ("9 unchanged lines"), and plain-language notes above each group of changes ("Hooks: every session
  reports its status. Your own hooks stay as they are"). Its header shows the file path and where the
  backup goes, or "New file".
- **FR-15** A footer repeats the guarantees (backed up before writing, Disconnect removes exactly
  these lines, open sessions report from their next event) with Cancel and Connect buttons.
- **FR-16** The diff is accessible: a table with a caption, and added and removed lines announced as
  such, not only colored.

### Onboarding

- **FR-17** First launch shows detected tools with Connect buttons, each opening the review screen.
  Tools not found are shown as not installed, with a short note.
- **FR-18** Onboarding can be skipped and reopened from Settings.

### Settings

- **FR-19** Settings is reached from the bottom of the sidebar. The design has the Appearance section
  (theme: Light, System, Dark). This PRD adds an Integrations section: each integration with health
  (installed, connected, last event received, any problem such as managed settings, a missing helper
  or a drifted entry) and Connect or Disconnect.
- **FR-20** Settings also holds the session ignore list (PRD 03, FR-18), retention, start at login
  (PRD 06) and backup restore. It has no permission hold time: the hold lasts until answered (spec
  question Q82).
- **FR-21** Onboarding and the Settings sections beyond Appearance have no design yet. A design task
  adds them, in dark and light, before their UI is built.

## Acceptance criteria

- **AC-1** For a corpus of real-world-shaped files (missing, empty, existing hooks on the same events,
  an existing status line, existing MCP servers, unusual formatting), connect then disconnect yields
  files byte-identical to the originals.
- **AC-2** The diff shown is exactly the change written (a test compares the preview with the files
  after applying).
- **AC-3** A backup exists before every write, including repairs; restoring returns the exact backup.
- **AC-4** With the app path changed, the next launch updates the guard script and entries to the new
  path and leaves all other bytes unchanged.
- **AC-5** With the app deleted, running a hook command through `sh -c` exits 0 with no output.
- **AC-6** With managed settings setting `allowManagedHooksOnly`, Connect shows the blocking message
  and writes nothing.
- **AC-7** Killing the process during a write never leaves a truncated file (atomic write test).
- **AC-8** After Connect, a newly started Claude Code session appears in Nakama with no further steps;
  an already running session appears from its next event.
- **AC-9** The review screen's file list, counts and folded diff match the planned edits for a fixture
  settings file, and the screen passes an axe check in both themes.

## Out of scope

- The status line, OpenCode and MCP targets themselves (PRDs 10, 11, 12).
- Linear key entry (PRD 13), which lives on the Settings screen but is owned by sync.
- Appearance settings behaviour (PRD 06).

## Dependencies

- PRD 01, PRD 04 (the helper and its hook list), PRD 03 (last event received, ignore list), PRD 06
  (shell, Settings route).

## Untested assumptions it depends on

- **Installer:** merging into the owner's real `~/.claude/settings.json` (existing hooks, status line,
  MCP servers) and Disconnect restoring it exactly.

## Open options

- **Format-preserving JSON editing** in Rust: a CST-preserving JSONC editor crate (keeps formatting
  and comments), or targeted text edits guided by a span-aware parse (minimal, but must be done
  carefully). Decide in the first installer task, by the corpus test (AC-1). `~/.claude.json` is large
  and rewritten by Claude Code itself, so whichever is chosen must also handle a concurrent write
  (re-read and re-plan if the file changed).

## Open questions

- Q10 (the MCP entry has no guard).

## Design references

Design canvas: Connect Claude Code (dark and light), Settings (dark and light).
