# Plan 05: Installer and onboarding

PRD: [05 Installer and onboarding](../prd/05-installer-and-onboarding.md)\
Milestone: [05 Installer and onboarding](https://github.com/atlowChemi/nakama/milestone/5)

### INS-P1 · Probe: merging into a real Claude Code config

- **Issue:** [#25](https://github.com/atlowChemi/nakama/issues/25)
- **Kind:** probe
- **Stage:** M1
- **Blocked by:** none
- **Build:** On copies of the owner's real `~/.claude/settings.json` and `~/.claude.json`, add hook
  entries, a wrapped status line and an MCP entry with candidate editing approaches, then remove them.
  Check byte-identical restore, how Claude Code reacts to the entries (including whether it rewrites
  the files), and whether a guard script keeps the agent as the helper's parent.
- **Touches:** `docs/probes/INS-P1-config-merge.md`, `docs/probes/scripts/`
- **Tests:** Byte comparison of before and after; sanitized shapes of the real files become corpus
  fixtures for INS-1.
- **Done when:** The write-up recommends the editing approach (PRD 05 open option) and confirms the
  guard and tagging scheme.

### INS-1 · Format-preserving JSON editing

- **Issue:** [#26](https://github.com/atlowChemi/nakama/issues/26)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** INS-P1, FND-1
- **Build:** A module that adds, replaces and removes Nakama's entries in JSON config files while
  preserving every other byte, using the approach INS-P1 chose.
- **Touches:** `crates/nakama-core/src/installer/json_edit*`
- **Tests:** Corpus test: for every fixture, add then remove is byte-identical; adding twice is
  idempotent; unusual formatting survives.
- **Done when:** PRD 05 AC-1 passes for the hooks entries.

### INS-2 · Integration target framework, guard script and Claude Code hooks target

- **Issue:** [#27](https://github.com/atlowChemi/nakama/issues/27)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** INS-1, HKH-1
- **Build:** The target interface (detect, plan, diff, apply, verify, repair, disconnect); a single
  sibling backup (`<file>.nakama-backup`) written
  before every write; atomic writes; re-planning if a file changed since preview; the guard script
  (`~/.nakama/bin/nakama-hook`); the Claude Code hooks target for every
  hook in PRD 04's table.
- **Touches:** `crates/nakama-core/src/installer/**`
- **Tests:** Preview equals applied change; backup exists before each write; atomic write survives a
  simulated crash; a hook command with the app missing exits 0 silently; disconnect removes exactly
  the added entries.
- **Done when:** PRD 05 AC-2, AC-3, AC-5 and AC-7 pass.

### INS-3 · Connect review screen and Disconnect

- **Issue:** [#28](https://github.com/atlowChemi/nakama/issues/28)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** INS-2, FND-4
- **Build:** The "Connect Claude Code" screen from the design: file list with counts, diff with line
  numbers, folds and notes, backup line, guarantees footer, Cancel and Connect. A minimal way to reach
  it before Settings exists (for example a first-run prompt), and a Disconnect action.
- **Touches:** `apps/desktop/src/screens/connect/**`, typed commands
- **Tests:** Component tests against a fixture plan (file list, counts, folded lines); axe check in
  both themes; an end-to-end test that Connect writes the planned files and Disconnect restores them.
- **Done when:** PRD 05 AC-8 and AC-9 pass for the hooks target.

### INS-4 · Verify and repair on launch

- **Issue:** [#29](https://github.com/atlowChemi/nakama/issues/29)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-2
- **Build:** On every launch, verify every connected target and the guard script; repair drifted
  entries and a moved app path, with backups; record repairs for Settings. An install marker per
  target tells "removed by the user" apart from "never installed", so a deliberate removal is shown
  in Settings and never silently re-added.
- **Touches:** `crates/nakama-core/src/installer/**`
- **Tests:** App path changed: entries updated, other bytes unchanged; entry removed by the user:
  not re-added, and shown as removed in Settings.
- **Done when:** PRD 05 AC-4 passes.

### INS-5 · Managed settings detection

- **Issue:** [#30](https://github.com/atlowChemi/nakama/issues/30)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-2
- **Build:** Read managed settings and user settings for `allowManagedHooksOnly` and
  `disableAllHooks`; block Connect with a clear message; flag a connected integration if policy
  changes later.
- **Touches:** `crates/nakama-core/src/installer/managed*`, the review screen
- **Tests:** Fixtures for each flag: Connect blocked, nothing written, message shown.
- **Done when:** PRD 05 AC-6 passes.

### INS-9 · Report a connected integration that is not reporting

- **Issue:** [#185](https://github.com/atlowChemi/nakama/issues/185)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-4
- **Build:** Spec question Q40: a Claude Code process that is running but has sent no event for a
  while marks the integration "not reporting" (`Health.reporting`, which INS-4 leaves
  `NotChecked`), with a hint to check `/doctor` for settings errors.
- **Touches:** `crates/nakama-core/src/installer/**`, ingest's last event time, the installer
  status
- **Tests:** A running Claude Code with no event past the threshold is "not reporting" with the
  hint; a recent event, or no Claude Code running, is not; no false alarm right after launch.
- **Done when:** Q40's answer is met.

### INS-8 · Version-aware hook plan

- **Issue:** [#133](https://github.com/atlowChemi/nakama/issues/133)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-2, HKH-P1b
- **Build:** Read the installed Claude Code version; install only the hooks it supports and delivers
  reliably (from HKH-P1 and HKH-P1b); retire entries an older version rejects; change nothing installed for a
  known version when the version cannot be read; install hooks that never return a decision as
  `async` where supported. INS-2 already picks the hook form from the version
  (`targets::claude_hooks::hook_form`: exec form from 2.1.139, the first version with `args`; a
  shell command line before it and for a fresh Connect with the version unknown, while installed
  entries keep their form then) and installs every non-decision hook except `Stop`, `StopFailure`
  and `SessionEnd` as `async` (Q34) on every version; this task reads the version and gates the
  rest. From [HKH-P1](../probes/HKH-P1-permission-events.md) and
  [HKH-P1b](../probes/HKH-P1b-second-capture.md): Claude Code 2.1.331 (Desktop) and the terminal's
  version delivered every hook Nakama installs today and all seven additional ones. The plan adds
  `Elicitation` and `ElicitationResult` (HKH-3), and `SubagentStart` and `SubagentStop` (HKH-6).
  All four are async: the helper never returns a decision, and none of them fires as a session
  ends. It leaves out `PostToolBatch`: nothing maps it, and it repeats every call's full output
  (62 KB for one `Read`). It also leaves out `PreCompact` and `PostCompact` unless HKH-6 shows a
  compacting state. Claude Code's changelog
  (<https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md>, read 2026-11-30) gives the
  first version for each: `Elicitation` and `ElicitationResult` 2.1.76, `SubagentStart` 2.0.43,
  `SubagentStop` 1.0.41. Since 2.1.101, an unknown event name is skipped with a warning instead of
  voiding the file. These come from a summary of the changelog, not a line-by-line check, so INS-8
  confirms them before relying on them. INS-8 checked the changelog line by line (2026-12-01): all
  four hold, as do the first versions of Nakama's own hooks, which the plan gates too. No entry adds
  `PostToolUseFailure`: the first entry that names it, 2.1.119, is used, marked as unconfirmed
  (`claude_hooks::FIRST_VERSIONS`). Every supported version runs `async`. What the launch check
  changes on its own when the version changes, the oldest version supported (2.1.101) and the plan
  for an unknown version are spec question Q51 (answered 2026-12-01). Claude Desktop runs its own
  bundled Claude Code (2.1.331 there, while the terminal's was 2.1.332), and both read the same
  `~/.claude/settings.json`, so the plan holds for the older of the two (spec question Q45,
  answered 2026-12-01). Hook payloads carry no Claude Code version, and
  `CLAUDE_CODE_EXECPATH` was in no record.
- **Touches:** `crates/nakama-core/src/installer/targets/claude_hooks*`
- **Tests:** Plans for a table of versions, including an unreadable version and a downgrade; the
  review diff shows only the planned hooks.
- **Done when:** PRD 05 FR-11a is met.

### INS-D1 · Design: onboarding and Settings sections

- **Issue:** [#31](https://github.com/atlowChemi/nakama/issues/31)
- **Kind:** design
- **Stage:** M5
- **Blocked by:** none
- **Build:** Add to the design canvas, in dark and light: first-launch onboarding (detected tools,
  Connect buttons, skip); Settings sections for Integrations (health, Connect and Disconnect), session
  ignore list, retention, start at login, Linear key, backups. (No permission hold time: Q82.)
- **Touches:** The design canvas
- **Tests:** None (design).
- **Done when:** The maintainer approves the boards.

### INS-6 · Onboarding flow

- **Issue:** [#32](https://github.com/atlowChemi/nakama/issues/32)
- **Kind:** task
- **Stage:** M5
- **Blocked by:** INS-D1, INS-3
- **Build:** First-launch onboarding with tool detection (Claude Code, OpenCode, Codex, `gh`), Connect
  per tool through the review screen, skip, and reopening from Settings.
- **Touches:** `apps/desktop/src/screens/onboarding/**`, detection in `nakama-core`
- **Tests:** Detection tests with fake home directories; onboarding shows each tool's state.
- **Done when:** A first launch on a clean account reaches a connected Claude Code in one flow.

### INS-7 · Settings: integrations and preferences

- **Issue:** [#33](https://github.com/atlowChemi/nakama/issues/33)
- **Kind:** task
- **Stage:** M5
- **Blocked by:** INS-D1, SHL-2, ING-7
- **Build:** The Settings sections designed in INS-D1, beyond Appearance.
- **Touches:** `apps/desktop/src/screens/settings/**`, typed commands
- **Tests:** Component tests per section; health reflects a fixture state; Disconnect from Settings
  restores files.
- **Done when:** PRD 05 FR-19 and FR-20 are met.
- **Sub-issues:**
  - INS-7a · Integrations section: health, Connect and Disconnect, repairs list ([#34](https://github.com/atlowChemi/nakama/issues/34))
  - INS-7b · Ignore list, retention and permission hold settings ([#35](https://github.com/atlowChemi/nakama/issues/35))
  - INS-7c · Backup restore ([#36](https://github.com/atlowChemi/nakama/issues/36))
