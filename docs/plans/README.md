# Plans and build order

Each plan in this folder breaks one [PRD](../prd/) into tasks of roughly one pull request each. This
page explains how the work is tracked on GitHub and the order it is built in.

## Tracking on GitHub

| In the docs                      | On GitHub                                                                                                 |
| -------------------------------- | --------------------------------------------------------------------------------------------------------- |
| A plan (`docs/plans/03-…md`)     | A **milestone** with the plan's name, linking back to the plan                                            |
| A task (`ING-3`)                 | An **issue** in that milestone, titled `ING-3 · …`                                                        |
| A task's sub-deliverables        | **Sub-issues** of the task's issue                                                                        |
| "Blocked by"                     | GitHub's **blocked by** issue relationships                                                               |
| Stage (`M1` … `M10`, `parallel`) | A `stage:…` **label**                                                                                     |
| Kind                             | A `kind:task`, `kind:probe`, `kind:decision` or `kind:design` label                                       |
| Everything                       | The [**Nakama v1** project](https://github.com/users/atlowChemi/projects/2), with Status and Stage fields |

The plan documents say _what_ to build and how to prove it; the issues track _who_ is building it and
where it stands. If a task changes while it is being built, update both. New tasks are added to the
plan first, then opened as issues with the same fields.

**Kinds:** `task` builds something. `probe` is a short experiment that tests an assumption from the
spec's "Not yet tested" list (or one found while planning) before the feature that depends on it;
it ends in a write-up in [../probes/](../probes/). `decision` records a choice the spec leaves open as
an ADR in [../adr/](../adr/), approved by the maintainer. `design` adds a missing board to the design
canvas.

**Stages** order the work. A stage is done when all its issues are closed. Work on the earliest open
stage, picking issues nothing open blocks. `parallel` tasks have no stage: they can be picked up any
time once unblocked.

## Where UI code goes

Since [ADR 0002](../adr/0002-ui-package.md), generic UI lives in `packages/ui` (`@nakama/ui`) and
screens in `apps/desktop`. Plans written before it name `apps/desktop/src/components/**` and
`apps/desktop/src/styles/**`. Read those paths as `packages/ui/src/**`, and put new generic pieces
there, with their stories.

## Stages

### M1 · First loop

The smallest end-to-end loop: a Claude Code hook event travels through the helper and the Unix socket
into the backend, updates session status, and shows up live in the UI, with the installer writing
the hook config.

**Demo that closes M1:** run the app with `pnpm tauri dev`; open Connect, review the diff of
`~/.claude/settings.json` and the guard script, confirm; start `claude` in a terminal and send a
prompt. The session appears under its project on Home as Working, turns Idle when the turn ends, and
Ended when the session exits. Disconnect restores the settings file byte for byte.

Tasks: FND-P1, FND-D1, FND-1, FND-2, FND-3, FND-4, FND-5, FND-6, SCH-1, SCH-2, SCH-3, ING-1, ING-2, ING-3, ING-4,
HKH-1, HKH-2, INS-P1, INS-1, INS-2, INS-3, SHL-1, HOM-1.

Deliberately not in M1: permissions and questions, liveness through kqueue (M1 relies on
`SessionEnd`), the menu bar, notifications, the full shell, signing.

```mermaid
flowchart LR
  FNDP1["FND-P1 probe: pnpm + Cargo"] --> FND1["FND-1 workspace"]
  FNDD1["FND-D1 UI framework"] --> FND3["FND-3 Tauri skeleton"]
  FND1 --> FND2["FND-2 CI"]
  FND1 --> FND3
  FND3 --> FND4["FND-4 tokens and fonts"]
  FND1 --> SCH1["SCH-1 event types"]
  SCH1 --> SCH2["SCH-2 schema + validation"]
  SCH2 --> SCH3["SCH-3 TS codegen + drift"]
  FND2 --> SCH3
  FND3 --> SCH3
  SCH3 --> FND5["FND-5 tsrs type-aware lint"]
  FND5 --> FND6["FND-6 Vue on tsrs"]
  SCH1 --> ING1["ING-1 reducer"]
  ING1 --> ING2["ING-2 SQLite"]
  ING2 --> ING3["ING-3 socket server"]
  SCH2 --> ING3
  ING3 --> ING4["ING-4 UI bridge"]
  SCH3 --> ING4
  SCH1 --> HKH1["HKH-1 helper skeleton"]
  FND1 --> HKH1
  HKH1 --> HKH2["HKH-2 hook mapping"]
  INSP1["INS-P1 probe: config merge"] --> INS1["INS-1 JSON editing"]
  FND1 --> INS1
  INS1 --> INS2["INS-2 targets + guard"]
  HKH1 --> INS2
  INS2 --> INS3["INS-3 Connect review"]
  FND4 --> INS3
  FND4 --> SHL1["SHL-1 status components"]
  ING4 --> HOM1["HOM-1 live projects"]
  SHL1 --> HOM1
```

### M2 · Never miss a blocked agent

Permissions, questions and Desktop questions make a session Needs you; sessions end when their
process exits; the menu bar shows the count, notifications fire, and the full window shell exists.
Home gains counts and Needs you cards (read-only). The installer repairs itself and detects managed
settings.

Tasks: ING-P1, ING-5, ING-6, ING-7, ING-8, HKH-P1, HKH-P1b, HKH-P2, HKH-3, HKH-4, HKH-5, HKH-6, HKH-7, HKH-8, INS-4, INS-5,
INS-8, INS-9, SHL-8, SHL-2, SHL-P1, SHL-3, SHL-4, SHL-D1, SHL-D2, SHL-5, HOM-2, HOM-3, HOM-4, HOM-5,
HOM-6.

### M3 · Read and reply

The Agents screen shows conversations live; permissions, quick replies and messages work from Home,
the popover and the conversation.

Tasks: SCH-4, CNV-P1, CNV-D1, CNV-1, CNV-2, CNV-3, CNV-4, CNV-5, CNV-6, CNV-7, RPL-P1, RPL-P2, RPL-P3,
RPL-P4, RPL-1, RPL-2, RPL-3, RPL-4, RPL-5.

### M4 · Know your budget

Claude and Codex limits, pace projections, and API-equivalent cost.

Tasks: USG-P1, USG-P2, USG-1, USG-2, USG-3, USG-4, USG-5, USG-6.

### M5 · First release

A signed, notarized `.dmg` with onboarding, full Settings, search, accessibility checks, updates and
the user-facing docs. After M5, Nakama does everything Claude Code users need day to day.

Tasks: INS-D1, INS-6, INS-7, SHL-6, SHL-7, PKG-P1, PKG-1, PKG-2, PKG-3, PKG-4, DOC-2.

### M6 · OpenCode

Tasks: OPC-P1, OPC-1, OPC-2, OPC-3, OPC-4.

### M7 · Agent panels

Tasks: MCP-P1, MCP-1, MCP-2, MCP-3, MCP-4, MCP-5, DOC-3.

### M8 · Workstreams

Git, GitHub and Linear sync, the workstream model, and the Summary screen without the aggregator.

Tasks: SYN-P1, SYN-D1, SYN-1, SYN-2, SYN-3, SYN-4, SUM-1, SUM-2, SUM-3, SUM-4, SUM-5, SUM-6.

### M9 · Aggregator

Tasks: SUM-D1, AGG-P1, AGG-1, AGG-2, AGG-3, AGG-4, AGG-5.

### M10 · Stats

Tasks: STA-1, STA-2, STA-3.

### parallel · Any time

The name probe and the docs site foundation, which nothing else waits on (except the release, which
needs the name).

Tasks: PKG-P2, DOC-D1, DOC-1, DOC-4, DOC-5.

## How the plans depend on each other

Arrows point from a plan to the plans that build on it.

```mermaid
flowchart TB
  P01["01 Foundation"] --> P02["02 Schema"]
  P02 --> P03["03 Ingest and status"]
  P02 --> P04["04 Hook helper"]
  P03 --> P04
  P04 --> P05["05 Installer"]
  P03 --> P05
  P01 --> P06["06 App shell"]
  P03 --> P06
  P03 --> P07["07 Home"]
  P06 --> P07
  P03 --> P08["08 Conversation"]
  P04 --> P08
  P06 --> P08
  P04 --> P09["09 Replies"]
  P07 --> P09
  P08 --> P09
  P05 --> P10["10 Usage"]
  P08 --> P10
  P05 --> P11["11 OpenCode"]
  P08 --> P11
  P09 --> P11
  P05 --> P12["12 Panels and MCP"]
  P07 --> P12
  P03 --> P13["13 Sync"]
  P05 --> P13
  P13 --> P14["14 Workstreams and Summary"]
  P12 --> P14
  P07 --> P14
  P14 --> P15["15 Aggregator"]
  P10 --> P15
  P13 --> P16["16 Stats"]
  P04 --> P17["17 Packaging"]
  P05 --> P17
  P01 --> P18["18 Docs site"]
  P12 --> P18
```

Stages, with an arrow wherever a task in one stage is blocked by a task in another:

```mermaid
flowchart LR
  M1["M1 First loop"] --> M2["M2 Needs you"]
  M2 --> M3["M3 Read and reply"]
  M3 --> M4["M4 Budget"]
  M4 --> M5["M5 First release"]
  M3 --> M6["M6 OpenCode"]
  M3 --> M7["M7 Panels"]
  M2 --> M8["M8 Workstreams"]
  M5 -. "SYN-3 needs Settings" .-> M8
  M7 -. "SUM-3 needs the MCP server" .-> M8
  M8 --> M9["M9 Aggregator"]
  M4 --> M9
  M7 --> M9
  M8 --> M10["M10 Stats"]
```

The stage numbers are a recommended order, not a strict one. M6 and M7 only need M3, so they can run
alongside M4 and M5. Most of M8 only needs M2: the Linear task waits for Settings (M5) and agent
reports wait for the MCP server (M7).

## Plans

| Plan                                                            | Milestone on GitHub                                                                 |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| [01 Foundation](01-foundation.md)                               | [01 Foundation](https://github.com/atlowChemi/nakama/milestone/1)                   |
| [02 Schema and wire contract](02-schema-and-wire-contract.md)   | [02 Schema and wire contract](https://github.com/atlowChemi/nakama/milestone/2)     |
| [03 Session ingest and status](03-session-ingest-and-status.md) | [03 Session ingest and status](https://github.com/atlowChemi/nakama/milestone/3)    |
| [04 Claude Code hook helper](04-claude-code-hook-helper.md)     | [04 Claude Code hook helper](https://github.com/atlowChemi/nakama/milestone/4)      |
| [05 Installer and onboarding](05-installer-and-onboarding.md)   | [05 Installer and onboarding](https://github.com/atlowChemi/nakama/milestone/5)     |
| [06 App shell](06-app-shell.md)                                 | [06 App shell](https://github.com/atlowChemi/nakama/milestone/6)                    |
| [07 Home](07-home.md)                                           | [07 Home](https://github.com/atlowChemi/nakama/milestone/7)                         |
| [08 Conversation view](08-conversation-view.md)                 | [08 Conversation view](https://github.com/atlowChemi/nakama/milestone/8)            |
| [09 Replies](09-replies.md)                                     | [09 Replies](https://github.com/atlowChemi/nakama/milestone/9)                      |
| [10 Usage and cost](10-usage-and-cost.md)                       | [10 Usage and cost](https://github.com/atlowChemi/nakama/milestone/10)              |
| [11 OpenCode](11-opencode.md)                                   | [11 OpenCode](https://github.com/atlowChemi/nakama/milestone/11)                    |
| [12 Agent panels and MCP](12-agent-panels-and-mcp.md)           | [12 Agent panels and MCP](https://github.com/atlowChemi/nakama/milestone/12)        |
| [13 Git, GitHub and Linear sync](13-git-github-linear-sync.md)  | [13 Git, GitHub and Linear sync](https://github.com/atlowChemi/nakama/milestone/13) |
| [14 Workstreams and Summary](14-workstreams-and-summary.md)     | [14 Workstreams and Summary](https://github.com/atlowChemi/nakama/milestone/14)     |
| [15 Aggregator](15-aggregator.md)                               | [15 Aggregator](https://github.com/atlowChemi/nakama/milestone/15)                  |
| [16 Stats](16-stats.md)                                         | [16 Stats](https://github.com/atlowChemi/nakama/milestone/16)                       |
| [17 Packaging and release](17-packaging-and-release.md)         | [17 Packaging and release](https://github.com/atlowChemi/nakama/milestone/17)       |
| [18 Docs site](18-docs-site.md)                                 | [18 Docs site](https://github.com/atlowChemi/nakama/milestone/18)                   |
