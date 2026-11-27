# Plan 05: Installer and onboarding

PRD: [05 Installer and onboarding](../prd/05-installer-and-onboarding.md)

### INS-P1 · Probe: merging into a real Claude Code config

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

- **Kind:** task
- **Stage:** M1
- **Blocked by:** INS-1, HKH-1
- **Build:** The target interface (detect, plan, diff, apply, verify, repair, disconnect); backups
  before every write; atomic writes; re-planning if a file changed since preview; the guard script
  (`~/.nakama/bin/nakama-hook` per the design, subject to Q6); the Claude Code hooks target for every
  hook in PRD 04's table.
- **Touches:** `crates/nakama-core/src/installer/**`
- **Tests:** Preview equals applied change; backup exists before each write; atomic write survives a
  simulated crash; a hook command with the app missing exits 0 silently; disconnect removes exactly
  the added entries.
- **Done when:** PRD 05 AC-2, AC-3, AC-5 and AC-7 pass.

### INS-3 · Connect review screen and Disconnect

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

- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-2
- **Build:** On every launch, verify every connected target and the guard script; repair drifted
  entries and a moved app path, with backups; record repairs for Settings.
- **Touches:** `crates/nakama-core/src/installer/**`
- **Tests:** App path changed: entries updated, other bytes unchanged; entry deleted by hand: restored
  and recorded.
- **Done when:** PRD 05 AC-4 passes.

### INS-5 · Managed settings detection

- **Kind:** task
- **Stage:** M2
- **Blocked by:** INS-2
- **Build:** Read managed settings and user settings for `allowManagedHooksOnly` and
  `disableAllHooks`; block Connect with a clear message; flag a connected integration if policy
  changes later.
- **Touches:** `crates/nakama-core/src/installer/managed*`, the review screen
- **Tests:** Fixtures for each flag: Connect blocked, nothing written, message shown.
- **Done when:** PRD 05 AC-6 passes.

### INS-D1 · Design: onboarding and Settings sections

- **Kind:** design
- **Stage:** M5
- **Blocked by:** none
- **Build:** Add to the design canvas, in dark and light: first-launch onboarding (detected tools,
  Connect buttons, skip); Settings sections for Integrations (health, Connect and Disconnect), session
  ignore list, retention, permission hold time, start at login, Linear key, backups.
- **Touches:** The design canvas
- **Tests:** None (design).
- **Done when:** The maintainer approves the boards.

### INS-6 · Onboarding flow

- **Kind:** task
- **Stage:** M5
- **Blocked by:** INS-D1, INS-3
- **Build:** First-launch onboarding with tool detection (Claude Code, OpenCode, Codex, `gh`), Connect
  per tool through the review screen, skip, and reopening from Settings.
- **Touches:** `apps/desktop/src/screens/onboarding/**`, detection in `nakama-core`
- **Tests:** Detection tests with fake home directories; onboarding shows each tool's state.
- **Done when:** A first launch on a clean account reaches a connected Claude Code in one flow.

### INS-7 · Settings: integrations and preferences

- **Kind:** task
- **Stage:** M5
- **Blocked by:** INS-D1, SHL-2, ING-7
- **Build:** The Settings sections designed in INS-D1, beyond Appearance.
- **Touches:** `apps/desktop/src/screens/settings/**`, typed commands
- **Tests:** Component tests per section; health reflects a fixture state; Disconnect from Settings
  restores files.
- **Done when:** PRD 05 FR-19 and FR-20 are met.
- **Sub-issues:**
  - INS-7a · Integrations section: health, Connect and Disconnect, repairs list
  - INS-7b · Ignore list, retention and permission hold settings
  - INS-7c · Backups list and restore
