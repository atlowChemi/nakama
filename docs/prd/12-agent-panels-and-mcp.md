# PRD 12: Agent panels and MCP

## Goal

Agents draw live, structured views in Nakama through an MCP server: a benchmark run streams a results
table, a PR-stack agent keeps its CI and review status current. Panels are declarative data rendered
by Nakama's own components, and each session can only change its own.

## User stories

- As an agent (or its author), I create and update a table, key-value list, progress bar, log or
  markdown panel with MCP tool calls.
- As a developer, I see panels on Home, each labelled with the session that drew it and when.
- As a script author without an agent, I write panels from the command line.
- As a developer, I trust that one session cannot change another's panels, and that panel content
  cannot run code in Nakama.

## Functional requirements

### Transport

- **FR-1** The helper doubles as a stdio MCP server (`nakama mcp`). Claude Code and OpenCode launch it
  like any local MCP server; it relays each call to the app over the Unix socket as a request and
  returns the app's response.
- **FR-2** Installer targets register it at user scope for each connected tool: the `nakama` entry in
  `~/.claude.json` for Claude Code (shown in the "Connect Claude Code" review), and OpenCode's MCP
  config (PRD 11).
- **FR-3** `nakama push` writes panels from scripts with no agent, using the same operations.

### Tools

| Tool                | Purpose                                                                                      |
| ------------------- | -------------------------------------------------------------------------------------------- |
| `panel_upsert`      | Create or replace a whole panel: id, title, kind, body                                       |
| `panel_rows_upsert` | Add or update table rows by row id                                                           |
| `panel_rows_remove` | Remove table rows by id                                                                      |
| `panel_log_append`  | Append lines to a log panel                                                                  |
| `panel_remove`      | Remove a panel                                                                               |
| `workstream_report` | Report which workstream and phase this session is on, with its PR, branch or ticket (PRD 14) |

- **FR-4** Tool input schemas are the JSON Schemas generated from the Rust types (PRD 02).

### Panel kinds

- **FR-5** Declarative only: no agent-supplied HTML, scripts or styles.
  - **table:** typed columns (text, number, status, link, duration) and rows with stable ids.
  - **kv:** labelled values.
  - **progress:** value, max, label.
  - **log:** lines, trimmed to a maximum (default 500).
  - **markdown:** rendered text, up to 50,000 characters, sanitized as in PRD 08.
- **FR-6** Status cells use the shared status vocabulary and dot shapes; link cells open in the
  browser only for `https` URLs.

### Ownership and lifetime

- **FR-7** A panel belongs to the session that created it and is labelled with it ("drawn by
  <session> · 30s ago").
- **FR-8** Each session's MCP connection gets a per-session token, so a session can only change its
  own panels. (How the MCP server learns its session and receives the token: spec question Q10.)
  Panels from `nakama push` belong to a named script owner.
- **FR-9** When a session ends, its panels stay visible, marked stale, until removed or until the
  retention period (default 24 hours) passes.

### Display

- **FR-10** Home's Agent panels section shows live panels (PRD 07, FR-6); updates appear within a
  second.

## Acceptance criteria

- **AC-1** An MCP client test lists the six tools with input schemas equal to the generated JSON
  Schemas.
- **AC-2** Each panel kind renders from a fixture; a markdown panel containing HTML or script renders
  as text.
- **AC-3** A session calling `panel_rows_upsert` on another session's panel gets an error and the
  panel is unchanged.
- **AC-4** A log panel keeps only its last 500 lines; a 60,000-character markdown body is rejected by
  validation.
- **AC-5** After the owner session ends, its panels show as stale and disappear after the retention
  period (tested with a fake clock).
- **AC-6** `nakama push` creates and updates a table panel from a shell script.
- **AC-7** With Nakama not running, MCP tool calls return a clear error to the agent within 1 second
  and the session is otherwise unaffected.

## Out of scope

- How `workstream_report` changes workstreams (PRD 14).
- Interactive panels (buttons, inputs): panels are display only.

## Dependencies

- PRD 02 (types, request and response framing), PRD 03 (storage, sessions), PRD 05 (installer), PRD 07
  (Home section).

## Untested assumptions it depends on

None in the spec's list. The session identity mechanism (Q10) needs a short probe before the
ownership task.

## Open questions

- Q10 (MCP session identity, per-session token, the unguarded MCP entry, and `push` ownership).

## Design references

Design canvas: Home, Agent panels section.
