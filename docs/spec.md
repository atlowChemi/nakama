# Nakama: Product Specification

_Author: Chemi Atlow · 2026-11-27. Copied from the maintainer's working document; answers to the [spec questions](spec-questions.md) take precedence where they differ._

## Overview

Nakama is a local macOS app that shows every AI coding session you are running, which ones need you, and what all of them add up to, in one place you can act from.

The name is Japanese (仲間, nakama): your companions, the crew you go through things with. Read in Hebrew (נקמה, nekama) it means revenge: your crew of agents, and your revenge on the overhead of herding it.

### The problem

A developer working with agents runs many sessions at once: Claude Code in several terminals, Claude Code inside the Claude Desktop app, OpenCode, Codex, and sessions started by other tools. Each lives in its own window. Nothing answers three questions at a glance:

- Which sessions are blocked on me right now, and since when?
- What is each session doing, and what did it say?
- Across tickets, phases, pull requests and repos, what am I actually in the middle of?

Existing tools only see agents they launch themselves, so sessions started elsewhere (above all, Claude Code sessions in Claude Desktop) are invisible to them. Nakama observes sessions wherever they were started.

### Who it is for

One developer on their own Mac, running several agent sessions in parallel across work and personal projects. Not a team tool, not a server, not a cloud service.

### Goals

1. **Never miss a blocked agent.** A session waiting on a permission or a question is visible within seconds, with a native notification and a menu bar count.
2. **Act without switching windows.** Approve or deny permissions, answer questions, and message a session from Nakama.
3. **See the whole picture.** Read any session's full conversation, and see workstreams (tickets, phases, PRs) across all agents and repos.
4. **Know your budget.** Live subscription limits for Claude and Codex, and what the usage would cost on the API.
5. **Feel the progress.** Personal stats on commits, pull requests and reviews that motivate rather than rank.

### Product principles

- **Zero manual setup.** Installing the app and clicking Connect is the whole setup. Nakama writes every config change itself, shows it first, and can undo it.
- **Observe, never own.** Nakama never launches or wraps agents. Sessions report themselves; Nakama must not slow them down or break them, even when Nakama is not running.
- **Local and private.** Everything stays on the machine. No account, no server, no telemetry.
- **Facts over guesses.** Data from a real source (GitHub, Linear, the agent itself) always wins over inference, and inferred data is always marked as such.
- **Honest about limits.** Where Nakama cannot do something exactly (a message from Nakama is not the same as typing in the session), the UI says so.

## Scope

Nakama v1 is a signed macOS app, delivered as a `.dmg`, for Claude Code first, with OpenCode and Codex as further sources.

| Source                                               | Session status                      | Conversation | Reply | Usage limits |
| ---------------------------------------------------- | ----------------------------------- | ------------ | ----- | ------------ |
| Claude Code CLI (any terminal, IDE, or launcher app) | Yes                                 | Yes          | Yes   | Yes          |
| Claude Code in Claude Desktop (the Code tab)         | Yes                                 | Yes          | Yes   | Yes          |
| OpenCode                                             | Yes                                 | Yes          | Yes   | No           |
| Codex                                                | Not in v1                           | Not in v1    | No    | Yes          |
| GitHub, Linear                                       | Not sessions: workstreams and stats |              |       |              |

### Out of scope

- **Regular Claude chats** in Claude Desktop or claude.ai. They expose no hooks, so no tool can see their state.
- **Cowork sessions.** They run in an isolated environment that cannot reach a socket on the Mac.
- **Starting new sessions** from Nakama. Nakama observes and replies; it does not launch agents.
- **Teams and sharing.** One user, one machine.
- **Windows and Linux.** The architecture does not rule them out, but v1 is macOS only.
- **Remote access** (phone, other machines). A later option through a Cloudflare Tunnel with Access, never by default.

## Core concepts

Everything in Nakama is built from seven concepts.

| Concept        | Definition                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Session        | One agent conversation, identified by its source and the source's own id (`claude-code:<session_id>`). Belongs to a project (the folder it was started in, which does not follow `cd`; a folder in a git repository, a linked worktree or a folder inside one included, belongs to the repository's main worktree, and a session started outside any repository, whatever started it, joins the first repository it works in, judged by its working directories and the folders its tool calls name: spec question Q83), was launched by an app (Desktop, a terminal, another tool), and may have been started from another session. |
| Session status | **Working** (mid-turn), **Needs you** (blocked mid-turn on a permission or a question), **Idle** (turn finished, nothing blocked), **Ended** (closed, or its process is gone).                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Attention      | Why a session needs you: a permission (a tool call to approve) or a question (the agent asked something, with optional answer options).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Workstream     | A unit of work you are carrying: a Linear ticket, a GitHub milestone, or an inferred project. Has phases, repos, and linked sessions.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Phase          | A step of a workstream: Planned, In progress, In review, Needs you, Merged or Done. Links to pull requests and sessions.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Panel          | A live table, key-value list, progress bar, log or markdown block that an agent draws in Nakama through MCP tools.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Usage window   | A subscription limit measured over a duration (5 hours, a week), with percent used and reset time. Labelled by duration, never by slot.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

Two rules cut across all of them:

- **Needs you is not Idle.** Both mean you could act, but only Needs you means work is stalled. Needs you drives the menu bar badge and notifications; Idle never does.
- **Every fact has provenance.** Each workstream fact records its source: Linear or GitHub (synced), Agent (a session reported it), or Inferred (the aggregator's guess). Inferred facts render in italics until a real source confirms them.

## Experience

Nakama lives in the menu bar and opens a window with five screens; the design canvas is the visual reference for all of them, in dark and light.

### Shell

- **Menu bar first.** Nakama starts at login, has no Dock icon, and keeps running when its window is closed.
- **Menu bar icon** shows the Needs you count. Its popover lists those sessions, each with its ask and inline actions, and a link to open the window.
- **Notifications** fire when a session enters Needs you, naming the session and the ask. Clicking one opens that session. Nothing notifies on Idle.
- **Sidebar** with Home, Summary, Agents, Usage and Stats, and Settings at the bottom. Collapsible to an icon rail; the choice persists. Home shows the Needs you count as a badge. The footer lists connected sources.
- **Search** (⌘K) finds sessions and projects from anywhere.

### Home: what needs me right now?

1. **Summary counts:** Needs you (with the longest wait), Working, Idle, and the current usage windows.
2. **Needs you cards,** oldest first. Each shows project, launching app, wait time and the ask, and is answerable in place: Allow or Deny for permissions, the agent's own options for questions. A link opens the conversation.
3. **Summary strip:** one compact card per active workstream, with a phase track, counts per phase status, and the next step.
4. **Projects:** sessions grouped by project folder (where the session started, not its current working directory; a session started in no repository joins the first repository it works in; all worktrees and folders of one repository share a card, even after a worktree is deleted, and rows in a linked worktree show its branch), each row with status, title, current tool or last event, launching app and time in status. A session started from another one is nested under it in the same card, or says "Started from …" when it is in another. The title is the session's custom title, else Claude Desktop's title for it, else its latest prompt.
5. **Agent panels:** the live panels agents keep, each labelled with the session that drew it and when.

### Summary: what am I in the middle of?

- **Aggregator's notes** at the top: short cross-cutting observations, each tagged with its workstream.
- **Repo filter.**
- **One card per workstream:** id and title, tracker and state, repos, progress, a phase track, and a phase table (phase, status, pull request with CI and review state, agents on it now, source). Ends with the next step, in amber when it is waiting on you.
- **Not linked to a workstream:** live sessions with no workstream, each with a Link action.

### Agents: the conversation

- **Session list:** filter chips (All, Needs you, Working, Idle) with counts; rows show status, title, project, launching app, time and a one-line preview.
- **Conversation:** your prompts, Claude's messages, tool calls collapsed to one line each (expandable to their output), messages sent from Nakama marked with their delivery state, and the pending question or permission inline with its actions.
- **Composer:** sends a message to the session. Its helper text says the message arrives as one from another session and cannot approve permissions.
- **Details rail:** status, launching app, directory, mode and effort, process and liveness, start time, the agent's plan with progress, session token usage and API-equivalent cost, and a button to reveal the transcript file.

### Usage: my limits and cost

- **Limits** per provider: each window as a bar with a tick marking how far into the window you are. A bar ahead of its tick turns amber, with a projection in words ("you'll reach the limit in about 1h 10m, before it resets"). Each provider shows where its numbers came from and how fresh they are.
- **API-equivalent cost** for Today, 7 days or 30 days: totals, a daily chart split by provider, and breakdowns by model (input, output, cache tokens, cost) and by project. A note says subscription billing is flat and these figures are estimates at API list prices.
- The aggregator agent's own consumption is listed here like any other.

### Stats: how am I doing?

- **Headline numbers** for 7, 30 or 90 days with change against the previous period: commits, PRs merged, open PRs, approvals given, median time to merge.
- **Activity heatmap** (12 weeks) with the current and best streak, beside **personal bests** (most commits in a day, fastest merge, longest streak, most reviews in a day).
- **Donut charts** for commits by repo (with each repo's agent share) and for your pull requests (merged, open, closed).
- **Co-authors:** one bubble per co-author sized by shared commits, marked agent or pairing.
- **Reviews:** who you approved and who approved you, with counts.
- Stats compare you only with your own past, never with teammates.

### Settings

- **Theme:** Light, System or Dark. System is the default, follows the Mac's appearance live, and says which of the two it currently resolves to.
- **Every other preference** this spec mentions lives here too: integrations (see Onboarding), start at login ([PRD 06](prd/06-app-shell.md) FR-3), the ignore list, the Linear API key ([PRD 13](prd/13-git-github-linear-sync.md) FR-7), the aggregator's switch and limits, and data retention.

### Onboarding

On first launch Nakama detects installed tools (Claude Code, OpenCode, Codex, the GitHub CLI) and offers to connect each with one click. Before writing, it shows the exact change to each config file. Afterwards, a Settings screen lists every integration with its health (installed, last event received) and a Disconnect action.

### Visual language

- Neutral graphite (dark) and near-white (light) surfaces, following the system appearance with a manual override.
- Color carries meaning only: **amber** = needs you, **blue** = working, **gray** = idle. Each status also has its own dot shape (solid, spinning ring, hollow ring), so status never relies on hue.
- Inter for interface text, JetBrains Mono for paths, commands, ids, times and numbers.
- Text contrast at least 4.5:1, targets at least 44 px (buttons drawn 36 px tall, with a 44 px hit area; spec question Q31), real buttons and links throughout, full keyboard use.

## Integrations

Sessions report themselves to Nakama; Nakama never polls agents for status.

### Claude Code (CLI and Desktop)

Claude Code fires the same hooks in the terminal, IDEs and the Desktop app, from user settings in `~/.claude/settings.json`. Nakama registers command hooks that run its bundled helper, which maps each hook to a schema event, adds the agent's PID and the inbox socket path, and forwards it.

| Claude Code hook                                          | Nakama event                                                 | Status effect                               |
| --------------------------------------------------------- | ------------------------------------------------------------ | ------------------------------------------- |
| `SessionStart`                                            | `session.started` (title if set)                             | Idle                                        |
| `UserPromptSubmit`                                        | `turn.started` (prompt preview, `session_title`)             | Working                                     |
| `PreToolUse`                                              | `tool.started` (tool, one-line summary, folders it names)    | Working                                     |
| `PreToolUse` for `AskUserQuestion`                        | `attention.requested` (question, options)                    | Needs you                                   |
| `PostToolUse`, `PostToolUseFailure`                       | `tool.finished` (session started, for Desktop's start tools) | Working                                     |
| `PermissionRequest`, `Notification` (`permission_prompt`) | `attention.requested` (permission; a held message, Q86)      | Needs you                                   |
| `Stop`                                                    | `turn.finished` (`last_assistant_message` as preview)        | Idle, or Needs you after a Desktop question |
| `StopFailure`                                             | `turn.failed`                                                | Idle with error                             |
| `SessionEnd`                                              | `session.ended`                                              | Ended                                       |

Desktop-specific behaviour:

- Desktop ends a turn with its own question by calling an internal tool, `mcp__ccd_turn__wrap_up`, with an `ask` and button options. A `Stop` after such a call is **Needs you (question)**, not Idle, with the options offered as quick replies.
- Desktop's internal `mcp__ccd_turn__update_plan` reports plan progress ("step 2 of 4"), shown in the details rail.
- Desktop sets `CLAUDE_CODE_HOST_SESSION_ID` (its own session id, `local_<uuid>`) and `CLAUDE_CODE_SESSION_NAME` (its title for the session, generated or edited) in the environment of every Claude Code process it starts, and hooks inherit them. The helper sends both on every event, so Home shows Desktop's title for a session nobody named.
- A session starts another one by calling `mcp__ccd_session__start_session` or `mcp__ccd_session__hand_off_to_session`. The successful call's `PostToolUse` carries the new session's title in `tool_input.title`, and a `tool_response` whose text is `Started session "<title>" (session_id: local_<uuid>, name: …). …`: the id the new session's own processes carry as `CLAUDE_CODE_HOST_SESSION_ID`. A proposal answers `Proposed "<title>" (task_id: …)` and starts nothing. The helper sends only that id and the title; the backend links the two sessions as soon as it has both halves, in either order.
- Processes a session starts from its shell inherit `CLAUDE_CODE_HOST_SESSION_ID` (not `CLAUDE_CODE_SESSION_NAME`). Such a nested session reports another session's host id, so the backend counts a session as its host session's own only when it reported the id first (ever: the owner stays the owner after it moves on) or Desktop started it there under a new session id (`SessionStart` source `clear` or `resume`), and ignores the host id and title of any other.
- Sessions forked from Desktop's own interface are started by Desktop, not by a tool call, so they are not linked.
- These tools and variables are undocumented Desktop internals: optional enrichment, never required by the status machine (see the decision "Hook data only" below). Prefer the documented `Notification` type `agent_needs_input` if it proves to cover the same moment.

The helper must:

- Read only the fields it needs and never forward tool output, file diffs or full prompts.
- Exit 0 within a few hundred milliseconds whether or not Nakama is running, so it can never block or break a session.
- Be launched so that its parent process is the Claude Code process itself, which makes `$PPID` the right process for liveness.

Sessions started by other launchers (other launcher apps) report too, and their launching app is shown. Nakama keeps an ignore list for tool-internal agents (for example a launcher's own background agent in its support folder), editable in Settings.

### Claude usage limits

The Claude Code status line receives 5-hour and weekly `rate_limits` on Pro and Max plans. Nakama installs a status line forwarder that sends each payload to Nakama and then runs the user's existing status line command, if any, so nothing visible changes. The field has gone missing in some Claude Code versions, so the Usage screen shows freshness and degrades to "unknown".

### OpenCode

A small TypeScript plugin, installed into OpenCode's global plugins, forwards its events (`session.created`, `session.idle`, `session.error`, `permission.asked`, `permission.replied`, `question.asked`, message and tool updates) to Nakama as schema events. Replies use OpenCode's own server API, which supports sending messages and answering permissions directly.

### Codex

Codex is read, not hooked: Nakama watches `~/.codex/sessions/**/rollout-*.jsonl` and takes the `rate_limits` from `token_count` events for the Usage screen. Windows are classified by their duration, since Codex does not keep them in fixed slots.

### GitHub and Linear

- **GitHub** (through the user's `gh` authentication): pull requests, CI status, reviews and approvals for workstreams and Stats.
- **Local git history** for commits per repo, including private repos and unpushed work, and `Co-Authored-By` trailers for the agent share and co-authors.
- **Linear** (API key stored in the macOS Keychain): tickets assigned to the user, their state and any phases in their description.
- Both are polled, at most every few minutes, and are the authoritative source for the facts they cover.

### Installer rules

Connecting an integration changes another tool's config, so the installer follows strict rules:

1. Show a diff of every change and apply it only on confirmation.
2. Merge, never replace: touch only Nakama's own entries and keep everything else byte for byte.
3. Back up each file before every write.
4. Tag every entry Nakama adds, so Disconnect removes exactly those.
5. Wrap every hook command in a guard that `exec`s the helper if it exists and otherwise exits 0, so a deleted app never breaks a session.
6. On every launch, verify the entries are present and point at the current app path; repair them if the app moved or updated.
7. Detect managed settings that block user hooks (`allowManagedHooksOnly`, `disableAllHooks`) and say so instead of failing silently.

Claude Code picks up hook changes in running sessions, so sessions already open start reporting without a restart, typically from their next event. Nakama therefore creates a session from whatever event arrives first.

## Replying to agents

Nakama replies to Claude Code sessions through two supported channels with different powers, and labels each honestly.

| Channel              | Mechanism                                                                                                  | Can do                                                                                    | Cannot do                                                        |
| -------------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Permission decisions | `PermissionRequest` hook: the helper holds the request and returns Nakama's decision                       | Allow or deny a tool call, as you; answer `AskUserQuestion` (Q84)                         | Wait past Claude Code's hook timeout (one day, set by Nakama)    |
| Messages             | The session's inbox socket (`CLAUDE_CODE_MESSAGING_SOCKET`), the same channel cross-session messaging uses | Send free text; start a turn if the session is idle, or arrive between tool calls if busy | Approve anything, change configuration, or count as typed by you |
| Quick replies        | A message whose text is the chosen option                                                                  | Answer Desktop's next-step questions and questions in Claude's text                       | Press Desktop's own buttons; answer `AskUserQuestion` (RPL-P3)   |

### Permission decisions

- The helper holds a `PermissionRequest` while Nakama shows the card, until the user answers there or in the session's own prompt, which stays open the whole time (RPL-P1, Q82). Nakama adds no cap of its own. Its installed `PermissionRequest` hook entry sets Claude Code's hook timeout to one day (`timeout` 86400), because Claude Code's default would otherwise end the hold at 600 s. That day is a technical ceiling, not a product cap. It returns allow, deny or no decision.
- No decision, or Nakama not running, means the session goes on with its own prompt as if Nakama did not exist.
- `AskUserQuestion` also fires `PermissionRequest`. Nakama answers it there, allowing with the picked option in `answers` (Q84, confirmed by probe RPL-P4); a message cannot answer it (RPL-P3).
- Allowing is always for this one call. Nakama never writes permission rules.

### Messages

- The helper captures the session's socket path from its environment on the first event. Nakama never derives the path itself.
- Nakama posts one newline-delimited JSON line: `{"type":"user","message":{"role":"user","content":"…"}}`. This line format is known from Claude Code's own debug output and community use but is not yet in Anthropic's docs, so it lives in one small module, covered by a test run against each new Claude Code version.
- Nakama posts as an ordinary peer. It never sends the session's `CLAUDE_CODE_MESSAGING_TOKEN`, which would make the message count as the session's own child process and skip the inbound holds that protect sessions running without permission prompts. It would not make a reply count as the user's either: with the token, or from the session's own child, a message still arrives as another session's (RPL-P5).
- Sessions that bypass permission prompts hold peer messages for approval, and Desktop cannot show that dialog, so those messages expire (RPL-P2). A composer warning for such sessions is deferred (Q85). Nakama never declares a permission class to get past the hold. When a terminal session holds a message, its reminder ("A message from another session needs your approval") shows as its own kind of Needs you: "A message from another session needs your approval in the session", with no Allow or Deny, since the approval happens in the session (Q86).
- The socket returns nothing. Delivery is confirmed by watching the transcript: a message moves from **Sent** to **Delivered** when it appears there, and Claude's response streams in after it.

### Not in v1

- Replying to Codex sessions.
- Any reply path that injects input into a terminal (AppleScript, accessibility APIs). Fragile and unsafe by design. For Claude Desktop, probe RPL-P5 found Accessibility replies land as the user's own input; whether v1 builds them is open (Q90).

## Agent panels and the MCP server

Agents draw live, structured views in Nakama through an MCP server, so a benchmark run can stream a results table and a PR-stack agent can keep its CI and review status current.

### Transport

The Nakama helper binary doubles as a stdio MCP server (`nakama mcp`). Claude Code and OpenCode launch it like any local MCP server; it relays every call to the app over the Unix socket. The installer registers it at user scope for each connected tool. Scripts with no agent can use the same helper from the command line (`nakama push`) to write panels.

### Tools

| Tool                | Purpose                                                                             |
| ------------------- | ----------------------------------------------------------------------------------- |
| `panel_upsert`      | Create or replace a whole panel: id, title, kind, body                              |
| `panel_rows_upsert` | Add or update table rows by row id                                                  |
| `panel_rows_remove` | Remove table rows by id                                                             |
| `panel_log_append`  | Append lines to a log panel                                                         |
| `panel_remove`      | Remove a panel                                                                      |
| `workstream_report` | Report which workstream and phase this session is on, with its PR, branch or ticket |

Tool input schemas are the JSON Schemas generated from the Rust types, so the MCP contract cannot drift from the backend.

### Panel kinds

Panels are declarative: agents send data, Nakama renders it. No agent-supplied HTML, scripts or styles.

- **table:** typed columns (text, number, status, link, duration) and rows with stable ids
- **kv:** labelled values
- **progress:** value, max, label
- **log:** lines, trimmed to a maximum (default 500)
- **markdown:** rendered text, up to 50,000 characters

### Ownership

- A panel belongs to the session that created it and is labelled with it ("drawn by Cross-cloud exclusions · 30s ago").
- Each session's MCP connection gets a per-session token, so one session can only change its own panels.
- When a session ends, its panels stay visible, marked stale, until removed or until a retention period (default 24 hours) passes.

## Aggregator agent

The aggregator is a headless Claude Code run that fills the gaps the deterministic sources leave in the Summary view, and never overrides them.

### Sources, in order of trust

1. **Synced facts** (GitHub, Linear): pull request state, CI, reviews, ticket state. No intelligence needed.
2. **Deterministic links:** branch names that carry a ticket id (`alex/abc-123-fix-login`) link a session to its workstream without any model call.
3. **Agent reports** through `workstream_report`. A `SessionStart` hook adds one line of context reminding sessions the tool exists.
4. **Aggregator inference,** only for what the first three leave open.

### What it does

- Links sessions that nothing else linked to a workstream and phase.
- Proposes phases a ticket does not list, taken from session plans.
- Writes the **Aggregator's notes**: short cross-cutting observations a person would otherwise have to hold in mind ("#231 fails the test #204 already fixed"; "two sessions run Playwright on the same port").

### How it runs

- **Triggers:** after `turn.finished` events, debounced (at most once every few minutes), plus a manual Refresh. Never on a timer while nothing changes.
- **Inputs:** a compact digest built by the backend: changed sessions' previews and plans, branches, the current workstream model, recent GitHub and Linear changes. Never raw transcripts or tool output.
- **Output:** structured JSON written through the same MCP tools agents use, every item marked `inferred`.
- **Model:** a small, fast model by default, configurable.

### Trust rules

- Inferred items render in italics with the label Inferred.
- A synced fact or an agent report for the same item replaces the inference.
- The user can confirm an inference (it becomes a user fact) or dismiss it (it is never proposed again for that item).

### Cost limits

The aggregator spends the user's own subscription. Its runs are capped per hour, skipped while the Claude 5-hour window is above a threshold (default 80%), and its consumption is shown on the Usage screen like any other session. It can be turned off entirely; Summary then shows only synced facts and agent reports.

## Architecture and technical decisions

Nakama is one Tauri app whose Rust backend receives every source over a single user-only Unix socket, keeps state in SQLite, and drives a webview UI and the menu bar.

```mermaid
flowchart TB
  CC["Claude Code<br/>CLI and Desktop"] -->|hooks| H["nakama helper<br/>hooks, MCP"]
  OC["OpenCode<br/>sessions"] --> P["OpenCode plugin<br/>event forwarder"]
  CX["Codex<br/>rollout logs on disk"] --> W
  GH["GitHub, Linear<br/>and local git"] --> Y
  H -->|Unix socket| S
  P --> S
  subgraph APP["Nakama.app: Tauri, Rust backend in the app process"]
    S["Socket server<br/>validates with jsonschema, routes events"]
    W["Codex watcher<br/>rate limits"]
    Y["Sync<br/>git, GitHub, Linear"]
    S --> C
    W --> C
    Y --> C
    C["Core<br/>status reducer, kqueue liveness, transcript reader,<br/>workstreams, aggregator runner, usage estimates"]
    C --> DB["SQLite<br/>events, state, panels"]
    C --> UI["Webview UI<br/>typed Tauri events"]
    C --> MB["Menu bar<br/>badge, notifications"]
  end
  S -. replies .-> H
```

_Sessions report into one local app over a Unix socket._

The dashed line is the only path back to agents: permission decisions return through the helper, and messages go to each session's own inbox socket.

| Decision                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | Why                                                                                                                           | Rejected                                                                                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Native macOS app with **Tauri 2**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Small bundle on the system WebKit; the UI is web work, the strongest skill set; a web UI keeps remote access possible later   | Electron (ships Chromium and V8); egui, iced, gpui (rich tables, charts and markdown would be built by hand; no web reuse); Perry (pre-1.0)              |
| **Rust backend inside the app process**, running as a login-item menu bar app                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | No bundled JS runtime; one process; mature crates (tokio, rusqlite, notify, kqueue, rmcp)                                     | Node sidecar (ships V8); a separate LaunchAgent daemon (more moving parts with no benefit)                                                               |
| **Local only**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Work data never leaves the machine; no account or server                                                                      | Cloudflare Worker with Durable Objects (still needs a local forwarder for PIDs and logs, and moves work data off the machine)                            |
| **Unix domain socket**, user-only permissions                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Unreachable from browsers, no port to discover, no shared secret                                                              | Localhost TCP with a token file (any web page can reach localhost ports)                                                                                 |
| **One helper binary** in the bundle: hook command, stdio MCP server (`nakama mcp`), and `nakama push` CLI                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | Hooks need an executable; one small artifact serves all three roles                                                           | HTTP hooks (no parent PID, noisy failures when the app is down)                                                                                          |
| **kqueue** process-exit notifications for liveness                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Instant, zero polling, immune to PID reuse                                                                                    | Polling PIDs every few seconds                                                                                                                           |
| **Rust types are the single source of truth**: serde for parsing, schemars for JSON Schema (validation and MCP tool schemas), specta and tauri-specta for TypeScript types and typed commands and events                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | One definition; no consumer hand-writes a type                                                                                | Hand-written TS schemas; zod; ata as the source                                                                                                          |
| **Validate with the `jsonschema` crate** before deserializing                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Enforces the schema's limits that serde ignores (lengths, ranges, counts); fastest in our benchmark; pure Rust                | ata through its C API (slower on our schema, C++20 build)                                                                                                |
| **Nested event body**, not flattened                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Generated types stay complete                                                                                                 | serde `flatten` (shared fields dropped from generated TS types)                                                                                          |
| **SQLite**: append-only events plus current-state tables                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | Replay events through a fixed reducer                                                                                         | Key-value store only                                                                                                                                     |
| **Transcripts read in place**, on demand                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | Privacy and size                                                                                                              | Copying conversations into the database                                                                                                                  |
| **pnpm as the single entry point**: pnpm workspace, `cargo.enabled`, `rust-toolchain.toml`, `@tauri-apps/cli`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | `pnpm install` installs JS packages, crates and the Rust toolchain; `pnpm tauri dev` runs the app                             | Separate rustup and Cargo steps                                                                                                                          |
| **Hook data only** for Claude Desktop: Nakama reads what hooks see (their payloads and the environment Desktop gives Claude Code) and never Desktop's private files. It relies on these undocumented details: the variables `CLAUDE_CODE_HOST_SESSION_ID` and `CLAUDE_CODE_SESSION_NAME`; the tools `mcp__ccd_session__start_session` and `mcp__ccd_session__hand_off_to_session` (and `mcp__ccd_turn__wrap_up`, `mcp__ccd_turn__update_plan`); the start tools' response sentence, `Started session "<title>" (session_id: local_<uuid>, name: …). …`, read only from its start and the parenthesis right after the echoed title (found by matching the call's `tool_input.title`, else only when the sentence holds a single `" (session_id: `); that a proposal (`Proposed "<title>" (task_id: …)`) and an error result never take that form; `hand_off_to_session` answering with the same sentence (assumed, not recorded); and `SessionStart`'s `source`. `CLAUDE_CODE_HOST_SESSION_ID` is also inherited by processes a session starts from its shell (a `claude -p`, a background job), so a session counts as its host session's own only when it reported the id first, over all history, or Desktop started it there under a new session id (`SessionStart` source `clear`, or `resume`, which Desktop uses after it restarts); any other session reporting it (`startup`, `compact`, or a start never seen) is nested, and its host session id and title are ignored. Counting `resume` is a trade-off: a `claude -p --resume` run from a session's shell would pass for a successor and be linked, but that is much rarer than Desktop resuming its sessions, which a `clear`-only rule would leave untitled and unlinked after every restart. When these details change, Nakama mostly degrades: without the variables a session's title falls back to its latest prompt and it is not linked; without the tools or the sentence, sessions are not linked and show as unrelated rows. Some changes could instead produce a wrong link or title: a response that echoed caller text in a new place, a proposal that came to carry `session_id:`, a nested session first seen before its outer session (Nakama connected while both ran, until an older event of the outer one arrives), or a `claude -p --resume` from a session's shell. The parsing is kept strict to make these unlikely, and a wrong link is limited to where a row is drawn on Home. | Hooks are the integration Claude Code documents and the user already approved; everything stays inside the session's own data | Reading Desktop's session store under `~/Library/Application Support/Claude` (private, undocumented, changes without notice, holds far more than titles) |
| **OpenCode through a plugin**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Each OpenCode instance runs its own server on a random port, and its SSE stream has regressed before                          | Subscribing to each instance's SSE endpoint                                                                                                              |
| **Signed, notarized `.dmg` with the Tauri updater                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Installs without Gatekeeper warnings; updates in place                                                                        | Unsigned builds                                                                                                                                          |
| **Frontend tooling**: plain CSS with design tokens, oxlint and oxfmt; clippy and rustfmt for Rust                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | Matches the owner's conventions                                                                                               | Tailwind                                                                                                                                                 |

The UI framework inside the webview is open, to be chosen in the first PRD; it must work in WKWebView and consume the generated types.

## Data model and schema

One Rust crate, `nakama-schema`, defines every type that crosses a process boundary; all other representations are generated from it.

### Generated from the crate

- **JSON Schema** (schemars) for inbound validation and as MCP tool input schemas.
- **TypeScript types** (specta) for the UI and the OpenCode plugin, and typed Tauri commands and events (tauri-specta).
- A CI check regenerates all outputs and fails if the committed files differ.

### Wire format

- Producers send **batches** of messages; each message is a session event, a usage snapshot or a panel operation.
- A batch may carry a **request** (a permission decision, later an MCP call): the app stores the batch, then writes exactly one response line on the same connection. A batch without one gets nothing back.
- Every session event carries a schema version, a producer-generated id (for deduplication), a timestamp, the session key (source and session id), and optionally the agent PID, working directory, project folder, host session id and title (Claude Desktop's), parent session and the inbox socket path, plus a nested `body` tagged by `kind`.
- A `tool.finished` may carry the host session the call started (its id and title), which the backend uses to link a started session to the one that started it.
- Event kinds: `session.started`, `session.updated`, `session.ended`, `turn.started`, `tool.started`, `tool.finished`, `attention.requested` (permission, question with options, or a held message), `attention.resolved`, `turn.finished`, `turn.failed`.
- Usage snapshots carry the provider, where the numbers came from, when they were observed, and windows labelled by duration.
- Panel operations: upsert, rows upsert, rows remove, log append, remove.
- Limits live in the schema (preview lengths, log size, batch size) and are enforced at validation.

### Session status

```mermaid
stateDiagram-v2
  Idle --> Working: prompt or tool call
  Working --> Idle: turn finished or failed
  Working --> NeedsYou: permission or question
  NeedsYou --> Working: answered or resumed
  Idle --> Ended: session end or process exit
  Working --> Ended: session end or process exit
  NeedsYou --> Ended: session end or process exit
  state "Needs you" as NeedsYou
```

_Only a blocked turn puts a session in Needs you._

Status is a pure reducer over events: no clock, no I/O. Events older than the last applied one are ignored. Liveness (process exit via kqueue) and staleness are handled by the backend, which emits a synthetic `session.ended`. A `Stop` after a Desktop question maps to Needs you rather than Idle.

### Storage

| Table                               | Holds                                                                                                                           | Retention                               |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| `events`                            | Every accepted event, append-only                                                                                               | 7 days, configurable                    |
| `sessions`                          | Current state per session; source of truth                                                                                      | Until ended plus 7 days                 |
| `session_hosts`, `session_children` | Host session ids each session carried or started, to link sessions; rebuilt from the kept events, a trimmed session's rows kept | With their sessions                     |
| `deleted_host_reports`              | Which deleted session first reported each host session id, so a nested session stays nested                                     | While the host session holds a session  |
| `panels`                            | Current panel state, owner session, staleness                                                                                   | 24 hours after the owner ends           |
| `usage_snapshots`                   | Usage windows over time                                                                                                         | 90 days                                 |
| `workstreams`, `phases`, `links`    | Workstream model with provenance per fact                                                                                       | While active, then archived             |
| `stats_cache`                       | Aggregated git and GitHub figures                                                                                               | Refreshed hourly                        |
| `folders` (in `folders.db`)         | Each project folder's last known repository; a cache, safe to delete                                                            | While a stored session names the folder |
| `placements` (in `folders.db`)      | The repository card each session started outside any repository was placed on                                                   | With their sessions                     |

The `folders` table lives in a database of its own next to the session database, written only by the threads that resolve project folders, so ingest never waits on its lock. It holds only folders in a repository, and the resolver threads wait at most 100 ms for its lock before skipping a lookup or save. Losing it only regroups sessions whose folders were deleted, and lets sessions started outside any repository be placed again; a saved answer may name a repository's old location after the repository moves. The `placements` table, in the same file and written by a thread of its own, keeps where each session started outside any repository was placed, so a restart shows it on the same card.

Transcripts are never stored; the backend reads them from `transcript_path` while a conversation is open.

## Security and privacy

Nakama handles prompts, code and work data from every session, so it keeps all of it on the machine and exposes nothing to the network.

- **No TCP.** The backend listens only on a Unix domain socket in Nakama's support directory, readable and writable by the user alone. Browsers cannot reach Unix sockets, so no web page can post fake events or read data, and there is no port to discover or hijack.
- **No network egress** except GitHub and Linear APIs (and the aggregator's own Claude Code run). No telemetry, no crash reporting without explicit opt-in.
- **Minimal capture.** The hook helper forwards only the fields the schema defines. Tool output, file diffs and full prompts are never sent; transcripts are read in place, on demand, and never copied into Nakama's database.
- **Secrets** (Linear API key) live in the macOS Keychain. GitHub access reuses the user's `gh` authentication.
- **Validation at the boundary.** Every inbound message is validated against the generated JSON Schema before deserialization, so malformed or oversized input is rejected early.
- **Agents are untrusted input.** Panel content is data rendered by Nakama's own components, never HTML. Text from agents is never shown as UI controls or acted on.
- **Peer etiquette.** Messages are sent as ordinary peers without impersonation tokens (see Replying to agents).
- **Local threat model.** A process already running as the user can read the same files Nakama reads and edit the same configs. Nakama does not claim to defend against that.
- **Work data.** Nakama shows work repos, branch names and PR titles in a personal app. It never leaves the machine; remote access, if ever added, must be opt-in and authenticated.

## Validation

The core bet, that Claude Code sessions in Desktop can be observed and messaged from outside, was tested on the target Mac on 27 November 2026 (Claude Code 2.1.331) and holds.

### How it was tested

- **Hook probe:** a shell script registered on `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Notification`, `PermissionRequest` and `Stop` logged its own PID, its parent and grandparent processes, and the payload to `/tmp`. It ran against three concurrent Desktop sessions and terminal sessions started by other launcher apps.
- **Messaging probe:** a Desktop session printed its `CLAUDE_CODE_MESSAGING_SOCKET`; one JSON line was posted to it from a terminal with `nc -U`, and the resulting turn was observed in Desktop.
- **Validation benchmark:** ata built from source and called through its C API from Rust, against the `jsonschema` crate 0.63.2, on the exported ingest schema with valid and invalid payloads, median of 15 samples. Run on a single-core Linux sandbox, not the target Mac.
- **Schema crate:** compiles; the reducer's unit test and a serialization round-trip test pass.

### What was confirmed

| Finding                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Consequence for Nakama                                                                        |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Claude Code sessions in Desktop fire hooks from `~/.claude/settings.json`, like the CLI                                                                                                                                                                                                                                                                                                                                                                                            | Desktop is a first-class source with no special integration                                   |
| A hook's parent process is the Claude Code binary itself (Desktop's copy under `~/Library/Application Support/Claude/claude-code/<version>/`, launched by Desktop's `disclaimer` helper)                                                                                                                                                                                                                                                                                           | `$PPID` is the right PID for liveness, provided the hook guard `exec`s the helper             |
| Hooks run unsandboxed and can write to `/tmp`                                                                                                                                                                                                                                                                                                                                                                                                                                      | The Unix socket in Nakama's support directory is reachable                                    |
| Sessions already running started reporting after hooks were added, without a restart                                                                                                                                                                                                                                                                                                                                                                                               | No restart warning in onboarding; sessions appear mid-turn and must be created from any event |
| Desktop sessions in `auto` mode raised no permission prompts; turns ended with `mcp__ccd_turn__wrap_up` carrying an `ask` and options                                                                                                                                                                                                                                                                                                                                              | A `Stop` after a Desktop question is Needs you, with quick replies                            |
| Payloads carry `session_title` (`UserPromptSubmit`), `last_assistant_message` (`Stop`), `permission_mode`, `effort`, `prompt_id`                                                                                                                                                                                                                                                                                                                                                   | Titles and previews need no transcript reads                                                  |
| Every Claude Code process Desktop starts has `CLAUDE_CODE_HOST_SESSION_ID` (`local_<uuid>`) and `CLAUDE_CODE_SESSION_NAME` (its title) in its environment, which hooks inherit. A session started from another one is started by Desktop, not by its parent's process, and no variable names the parent; the parent's `PostToolUse` for `mcp__ccd_session__start_session` carries `tool_input.title` and a response naming `session_id: local_<uuid>`, the child's host session id | Desktop titles and parent links come from hook data, without reading Desktop's files          |
| Sessions launched by other apps (other launcher apps, including one launcher's own background agent) also reported                                                                                                                                                                                                                                                                                                                                                                 | Show the launching app; keep an ignore list                                                   |
| `PostToolUse` payloads include full command output and file diffs                                                                                                                                                                                                                                                                                                                                                                                                                  | The helper must strip them before forwarding                                                  |
| A line posted to the session's inbox socket (`/tmp/cc-socks/<pid>.sock`) started a new turn in an idle Desktop session, framed as a message from another session, and Claude answered                                                                                                                                                                                                                                                                                              | Messaging works; the socket returns nothing, so delivery is confirmed from the transcript     |
| On Nakama's ingest schema, the Rust `jsonschema` crate validated 3–4.5× faster than ata's C API, and ata's native build needed a C++20 toolchain and about 90 static libraries                                                                                                                                                                                                                                                                                                     | Validation uses `jsonschema`; no C++ in the build                                             |

### Not yet tested

Each item below is a short probe, ideally run before the feature that depends on it is built.

Since tested (2026-12-03): the permission hold ([RPL-P1](probes/RPL-P1-permission-hold.md)), transcript line types ([CNV-P1](probes/CNV-P1-transcripts.md)) and messages to bypass-permissions sessions ([RPL-P2](probes/RPL-P2-bypass-messages.md)).

- **Permission events in Desktop:** the probed sessions ran in `auto` mode and raised none; repeat in a session using the default permission mode.
- **`agent_needs_input`:** does this notification fire at the same moment as Desktop's `wrap_up` question? If so, it replaces the internal tool.
- **Desktop start tools:** the hooks reference leaves an MCP tool's `tool_response` shape to the tool. The helper reads the started session's id from a string or from `text` content blocks (bare or under `content`); record a sanitized `PostToolUse` of `mcp__ccd_session__start_session` and `hand_off_to_session` to confirm which form Desktop sends.
- **Session end and liveness in Desktop:** does closing a Desktop session fire `SessionEnd`, and does kqueue see the Claude Code process exit under Desktop's `disclaimer` wrapper?
- **Usage limits:** do `rate_limits` reach the status line on the owner's plan in the current Claude Code version, and does the forwarder wrap an existing status line command without visible change?
- **Installer:** merging into the owner's real `~/.claude/settings.json` (existing hooks, status line, MCP servers) and Disconnect restoring it exactly.
- **OpenCode:** plugin events and the reply API; nothing has been run yet.
- **Codex:** the `token_count` and `rate_limits` shape in the installed Codex version.
- **Build:** pnpm `cargo.enabled` with a Tauri 2 workspace, including the Rust toolchain install; menu bar mode, login item, notifications, signing and notarization.
- **GitHub, Linear and git:** sync for workstreams and Stats, including `Co-Authored-By` parsing.
- **Name:** is Nakama free enough as an app name and domain, given Heroic Labs' open-source game server of the same name?

## Risks and open questions

Nakama depends on several behaviours that are real today but not all documented, so each is isolated behind one module and degrades visibly when it changes.

| Dependency                                                                              | Status                                                            | If it changes                                                                        |
| --------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Claude Code hooks and payload fields                                                    | Documented                                                        | Low risk; follow the hooks reference                                                 |
| Inbox socket path and auth line                                                         | Documented                                                        | Low risk                                                                             |
| Inbox socket message line format                                                        | Undocumented; open documentation requests on the Claude Code repo | Replies stop; the composer shows "messaging unavailable" and everything else works   |
| Desktop's `ccd_turn` tools (`wrap_up`, `update_plan`)                                   | Undocumented internals                                            | Desktop questions show as Idle and plans disappear; fall back to `agent_needs_input` |
| Desktop's session variables (`CLAUDE_CODE_HOST_SESSION_ID`, `CLAUDE_CODE_SESSION_NAME`) | Undocumented internals                                            | Titles fall back to the latest prompt and sessions are not linked                    |
| Desktop's `ccd_session` start tools and their `session_id: local_<uuid>` response text  | Undocumented internals                                            | Sessions started from another one show as unrelated rows                             |
| Transcript JSONL format                                                                 | Internal                                                          | The conversation view skips lines it does not recognize instead of failing           |
| Status line `rate_limits`                                                               | Documented, but missing in some versions                          | Usage shows the last known value with its age, then "unknown"                        |
| Codex `rollout-*.jsonl` `token_count` events                                            | Undocumented                                                      | Codex usage shows "unknown"                                                          |
| pnpm Cargo support (`cargo.enabled`)                                                    | Documented, experimental                                          | Fall back to plain Cargo; `Cargo.lock` stays valid either way                        |

## V2 direction

**Not v1 scope.** This section records where Nakama may go after v1, so v1 is built in a way that does not block it. Nothing above changes to match it: where it conflicts with the sections above or with a spec question's answer, the v1 text stands until the maintainer answers the questions under [V2 direction](spec-questions.md#v2-direction) (Q60 to Q80). Draft boards for it are on the design canvas's V2 direction page: Home V2, Pull requests, New session and Owned session, each in dark and light.

### Why

v1's Home shows everything that is true: counts, waiting cards, workstreams, projects, panels and usage. For a tool meant to reduce mental load, that is too many moving parts. V2's Home shows only what the user has to decide next, and keeps the rest one click away.

### A calmer Home

- **Two cards,** Needs you and Working, each opening Agents with that filter. Idle gets no card: idle is the absence of news.
- **Needs you previews in place.** Hovering or focusing the Needs you card opens a popover listing the waiting sessions with the menu bar popover's actions (allow, deny, quick replies); it is the same component as the menu bar popover. A click still opens the filtered list. The source text also says it never opens on hover alone (Q68).
- **The user's tasks** below the cards, one row per task: its name, how it was grouped, a rollup of its agents' statuses, pull request progress, and the latest meaningful event or the next step (Q65).
- **Usage only as a warning,** when a window is on pace to run out before it resets. Otherwise usage lives on the Usage screen.
- **Projects leave Home.** Grouping by project folder becomes a grouping option on Agents.
- **Panels live inside their task,** since every panel belongs to a session and every session to a task. Home shows at most that a panel updated.

### Tasks replace workstreams

A task is a unit of work the user is carrying, whether or not a ticket exists for it. It can hold tickets, sessions, pull requests and panels. For example, three agents, one adding an export endpoint, one adding the matching import and one exposing both in the web app, form one task, "Bulk export and import". Summary becomes the task's detail view, opened from its row. Many users have one repository and no ticket tracker, so a task cannot depend on tickets or folders. How v1's milestone and inferred workstreams map to tasks is Q69.

### Grouping sessions into tasks

The cheapest and most reliable signal comes first; each step fills only what the earlier ones leave open.

1. **Explicit:** a ticket id in the branch name, or the agent's own report (`workstream_report`, later `task_report`; Q80).
2. **Ticket relations** in Linear or GitHub (below).
3. **Structural:** the same branch family, worktrees off the same branch, or stacked pull requests.
4. **Semantic:** the aggregator compares session titles, prompts and touched files and proposes a grouping, marked Inferred (Q80).
5. **User corrections:** merge, split or rename a task in one gesture. Corrections are ground truth, and the aggregator never undoes them.

### Ticket relations

Relations do not all mean "the same task", so each type has its own weight.

| Relation                                           | Weight | Rule                                                                                                                                       |
| -------------------------------------------------- | ------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Parent and sub-issue (Linear or GitHub sub-issues) | Strong | The top-most active parent defines the task; its sub-issues belong to it                                                                   |
| Blocks and blocked by                              | Medium | Grouped only while both tickets are actively worked on (Q70); otherwise shown as a dependency, so a long chain never merges unrelated work |
| Related, duplicate                                 | Weak   | A hint for the aggregator; never groups on its own                                                                                         |
| A pull request closes or references an issue       | Strong | The pull request joins the issue's task                                                                                                    |

### Pull requests

Pull requests are the other big source of "something is waiting on me", so V2 adds a Pull requests screen to the sidebar (Q66).

- **One list,** as in Agents, with filter chips and counts for All, Yours, Assigned to you and Review requested. The role is a chip on each row, not a group. Yours are also labelled with their task. Review requested covers requests to the user and to teams they belong to, labelled You or with the team's name.
- **Add by URL** any pull request from a repository the user can read, choosing its role as it is added.
- **Remove from view.** A removed pull request stays hidden until something new happens on it (a new review request, a new commit after the user's review), and removing it discards its stored AI review (Q67).
- **On Home,** waiting reviews are a separate count, never part of Needs you, which stays reserved for blocked agents.
- **The pull request view** shows unresolved review threads (file, line, author and latest reply, linking to GitHub); CI checks, failing first, each linking to its log; review state, approvals and merge blockers (conflicts, a branch behind its base, missing required checks or reviews); and the AI review, if there is one.
- **Requesting a review** on the user's own pull requests: on GitHub, from suggested reviewers (those already requested, those who requested changes and can be re-requested, and code owners of the touched paths), people or teams, as a normal review request (Q77). Optionally also a Slack message to a person or a channel, drafted by Claude from the pull request (what it does, what changed since the last review, what it is stacked on) and editable before sending; it needs a connected Slack integration (Q62, Q74, Q75). Nothing is requested or sent until the user confirms, in one action that does both.
- **AI review,** only when the user clicks New review, never automatically. The user picks one or more connected tools (Claude Code, Codex, OpenCode) and a model for each; findings from several are merged and deduplicated. It runs locally and read-only, in a temporary worktree at the pull request's head commit (Q76), as a tracked session: it shows in Agents while it works and its cost lands on Usage (Q75). It is stored locally with the commit it reviewed; new commits mark it Outdated, with a one-click rerun; it is deleted when the pull request is merged, closed or removed from view. It never posts to GitHub on its own: each finding has an explicit Post as comment, with a confirmation.
- **Sync** through the user's `gh` authentication, with batched GraphQL queries polled every few minutes, so rate limits are not a concern. Several GitHub accounts (for example work and personal) are supported, each through its own `gh` login (Q77).

### Starting sessions: Nakama as the hub

Without this, Nakama only helps finish work started elsewhere. In V2 it becomes the place where agent work starts, runs, is watched and is answered.

- **Principle change.** "Observe, never own" becomes "observe every session, own only the ones started in Nakama" (Q60). Sessions started elsewhere keep working exactly as in v1.
- **Two ways to start,** chosen per session:

  |             | Start here                                                                                                             | Open in…                                                       |
  | ----------- | ---------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
  | Runs        | As a process Nakama owns: Claude Code through the Claude Agent SDK, OpenCode and Codex through their server APIs (Q61) | In its usual home: a new terminal tab, or a launcher app (Q73) |
  | Messages    | Sent as the user, not as a peer                                                                                        | Peer messages, as in v1                                        |
  | Permissions | Asked by the session directly and answered in Nakama, with no hold timeout (Q64)                                       | Through the `PermissionRequest` hook, as in v1                 |
  | Window      | Agents is the session's whole window                                                                                   | Observed, as in v1                                             |

- **New session** (in Agents, ⌘N, and the menu bar) opens an empty conversation, not a form. Its empty state holds a prompt box, which is the whole start (sending the first message starts the session); four compact pickers above it, for tool, model, permissions and repository, each defaulting to the last used; and template buttons for repeated prompts (Q78). Nothing else is asked up front: a worktree or branch is something the session sets up when the prompt asks for it, and the session is grouped into a task afterwards like any other.
- **Owned sessions** render everything a terminal shows (streaming text, tool calls with their output, diffs, permission prompts and questions). They can be interrupted, stopped, and resumed in a terminal (`claude --resume <id>`), since owned and observed sessions share Claude Code's transcripts (Q72). They run under a small supervisor process that outlives the window and survives an app update, so closing or updating Nakama never stops running work; quitting Nakama asks whether to stop owned sessions or leave them running (Q63). They count toward Needs you, Working and Usage like any other session, with a small Owned label (Q71).

### What v1 does now so V2 is not a migration

Four small choices inside v1's existing tasks, none of which adds a v1 feature:

1. **A task container with typed links.** Model the entity as a container with typed links (task to ticket, ticket to ticket with its relation type, task to session, task to pull request, panel to session), each with provenance. A v1 workstream is then a task with one ticket ([PRD 14](prd/14-workstreams-and-summary.md)).
2. **Store ticket relations during sync:** parent and sub-issue, blocks, related and duplicate, and pull requests' closing references, although v1's screens do not use them ([PRD 13](prd/13-git-github-linear-sync.md)).
3. **One Needs you popover component,** used by the menu bar in v1 and by Home in V2 ([PRD 06](prd/06-app-shell.md)).
4. **Conversation rendering independent of the event source,** so the same components can render an owned session's live stream ([PRD 08](prd/08-conversation-view.md)).

### Where V2 conflicts with v1 decisions

Each is an open question; until it is answered, the v1 text stands.

- "Observe, never own" and "Starting new sessions" out of scope (Q60).
- The architecture's rejected Node sidecar and separate LaunchAgent daemon, against the Agent SDK's runtime and the supervisor (Q61).
- No network egress except GitHub and Linear (and Q13), against Slack messages (Q62).
- Q41 (the Dock's Quit and logout cannot be intercepted), against asking on quit (Q63).
- "Allowing is always for this one call" (Replying to agents › Permission decisions, and Q18), against the Owned session board's "Allow for this session" (Q64).
- Q22 (the next step comes from phases), against tasks without phases (Q65).
