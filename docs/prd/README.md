# Product requirement documents

Each PRD covers one capability that can be specified, built and accepted on its own terms. Each plan
in [../plans/](../plans/) matches one PRD and is one GitHub milestone.

| #   | PRD                                                          | Capability                                                            |
| --- | ------------------------------------------------------------ | --------------------------------------------------------------------- |
| 01  | [Foundation](01-foundation.md)                               | Workspace, toolchain, CI, Tauri skeleton, UI framework, design tokens |
| 02  | [Schema and wire contract](02-schema-and-wire-contract.md)   | `nakama-schema` crate, generated JSON Schema and TS, socket framing   |
| 03  | [Session ingest and status](03-session-ingest-and-status.md) | Socket server, SQLite, status reducer, liveness, retention            |
| 04  | [Claude Code hook helper](04-claude-code-hook-helper.md)     | The `nakama hook` binary: hook-to-event mapping and stripping         |
| 05  | [Installer and onboarding](05-installer-and-onboarding.md)   | Safe config edits, Connect and Disconnect, onboarding, Settings       |
| 06  | [App shell](06-app-shell.md)                                 | Window, sidebar, menu bar, popover, notifications, search, theming    |
| 07  | [Home](07-home.md)                                           | The "what needs me right now" screen                                  |
| 08  | [Conversation view](08-conversation-view.md)                 | Agents screen: session list, transcript, details rail                 |
| 09  | [Replies](09-replies.md)                                     | Permission decisions, messages, quick replies                         |
| 10  | [Usage and cost](10-usage-and-cost.md)                       | Claude and Codex limits, API-equivalent cost                          |
| 11  | [OpenCode](11-opencode.md)                                   | OpenCode plugin, conversation and replies                             |
| 12  | [Agent panels and MCP](12-agent-panels-and-mcp.md)           | `nakama mcp`, `nakama push`, panel kinds and ownership                |
| 13  | [Git, GitHub and Linear sync](13-git-github-linear-sync.md)  | Polling the real sources that workstreams and Stats rely on           |
| 14  | [Workstreams and Summary](14-workstreams-and-summary.md)     | Workstream model with provenance, linking, the Summary screen         |
| 15  | [Aggregator](15-aggregator.md)                               | The headless Claude Code run that fills gaps, within cost limits      |
| 16  | [Stats](16-stats.md)                                         | Personal commit, pull request and review stats                        |
| 17  | [Packaging and release](17-packaging-and-release.md)         | Signed, notarized `.dmg`, bundled helper, updates                     |
| 18  | [Docs site](18-docs-site.md)                                 | Public documentation on Cloudflare Workers                            |

## Why this split

The spec is organized by topic (experience, integrations, replies, architecture). The PRDs are
organized by **what can ship and be accepted independently**, following the data path:

1. **Contracts before producers and consumers.** The schema (02) is its own PRD because every
   producer (helper, plugin, MCP server) and consumer (backend, UI) depends on it, and its drift check
   protects all of them. Foundation (01) holds the tooling every other PRD assumes.
2. **Producers are separate from the backend.** The hook helper (04) runs inside other tools'
   processes under strict time and privacy limits, so it is specified on its own. Ingest and status
   (03) owns everything that happens after a message reaches the socket.
3. **The installer is a capability, not a detail of each integration.** Every integration edits
   another tool's config under the same seven rules. PRD 05 owns that machinery and the Claude Code
   hooks; later PRDs (usage, OpenCode, MCP) each add one installer target.
4. **Screens are split where their data sources differ.** Home (07) needs only session state to be
   useful; the conversation view (08) needs the transcript reader; replies (09) need a return path to
   agents. Each has a different risk profile and different untested assumptions.
5. **Usage and Codex go together.** Codex is only a usage source in v1, so it lives in Usage (10)
   rather than in a PRD of its own.
6. **Sync is shared infrastructure.** Workstreams (14) and Stats (16) both read git, GitHub and
   Linear, so the sync (13) is its own PRD and neither screen owns it.
7. **The aggregator is separate from Summary.** Summary must work with synced facts and agent
   reports alone (the aggregator can be turned off), so Summary (14) ships first and the aggregator
   (15) is an addition with its own cost controls.
8. **Shipping is its own PRD.** Signing, notarization, the bundled helper's path and updates (17)
   touch every other PRD's assumptions about where binaries live.
9. **The docs site** (18) is an addition to the spec, requested for the public repository.

## Template

Every PRD has: goal, user stories, functional requirements (`FR-n`), acceptance criteria (`AC-n`,
each testable), out of scope, dependencies, the spec's "Not yet tested" items it depends on, open
options where the spec leaves a choice, and design references. Requirements trace to sections of the
[product spec](../spec.md) by name.

The design canvas is the visual reference for every screen, in dark and light. Its boards: Home,
Summary, Agents, Usage, Stats, Settings (Appearance), Connect Claude Code (the installer's review
diff), and the Icon. Drafts for the menu bar popover and the ⌘K search palette (SHL-D1), and for
Unread and tool labels (SHL-D2), followed in M2. Onboarding, the rest of Settings, and confirming or
dismissing inferred facts have no design yet; the plans that need them start with a design task.

A separate V2 direction page on the canvas holds draft boards for after v1: Home V2, Pull requests,
New session and Owned session, each in dark and light. They are not v1 scope and no PRD builds them;
see the spec's [V2 direction](../spec.md#v2-direction).
