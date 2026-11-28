# Prior art

Projects that overlap with Nakama, what they do differently, and what Nakama took from them. Ideas
only: code is never copied without its license's attribution.

## Orca

[stablyai/orca](https://github.com/stablyai/orca) (MIT) is an agent IDE: it launches Claude Code,
Codex and many other CLI agents in its own terminals and chat, with worktrees, orchestration, bots in
Slack, Linear and GitHub, remote and cloud runtimes, and a mobile app. Reviewed on 2026-11-28 from its
README and source.

### Overlap

- "Needs you" as the central idea, ranked first.
- Claude Code hooks installed into `~/.claude/settings.json` through a managed script, merged next to
  the user's own hooks.
- A status line integration and per-agent usage limits.
- GitHub and Linear next to agent work; notifications when an agent needs you.

### Differences

- **Launch versus observe.** Orca's hook script exits unless it runs inside an Orca pane
  (`ORCA_PANE_KEY`), so sessions started elsewhere, including Claude Code in Claude Desktop, are not
  tracked. Nakama observes every session wherever it started, which is its reason to exist.
- **Replies.** Orca owns the terminal or chat the agent runs in. Nakama replies through the
  permission hook and the session's inbox socket.
- **Scope.** Orca is an Electron app for macOS, Windows and Linux supporting 20+ agents. Nakama is a
  local-only Tauri and Rust app for macOS, focused on observing, workstreams and personal stats.

### What Nakama took from it

| Finding                                                                                                                       | Where it landed                         |
| ----------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| More hooks matter: `Elicitation` and `ElicitationResult`, `PostToolBatch`, `PostCompact`, `SubagentStart` and `SubagentStop` | PRD 04, HKH-P1, HKH-3, HKH-6, Q7        |
| Hooks are installed per Claude Code version, retired on downgrade, untouched when the version is unknown                     | PRD 05 FR-11a, INS-8                    |
| Permission hooks may fail closed on empty stdout, so the hook prints `{}`                                                     | PRD 04 FR-4, PRD 09 FR-2, RPL-P1, RPL-1 |
| `PermissionRequest` is matched to its `PreToolUse` by agent id, agent type, tool and input, with a cap on open calls          | PRD 04 FR-11, Q4                        |
| A bounded spool of lifecycle events while the app is unreachable                                                              | Q5                                      |
| Background jobs and child agents inherit the session's environment; other CLIs import Claude Code's hooks                    | PRD 04 FR-12 to FR-15, HKH-5, Q28       |
| An install marker keeps repair from re-adding an entry the user removed                                                       | PRD 05 FR-6, INS-4                      |
| Non-decision hooks run `async` where supported, so they never hold the model request                                          | PRD 05 FR-11a                           |
| Limits from Claude's OAuth usage endpoint (undocumented; listed as an option only)                                            | Q14                                     |
| A "finished, not yet seen" ordering between Needs you and Idle                                                                | Q29                                     |
