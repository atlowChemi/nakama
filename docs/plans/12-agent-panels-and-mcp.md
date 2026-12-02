# Plan 12: Agent panels and MCP

PRD: [12 Agent panels and MCP](../prd/12-agent-panels-and-mcp.md)\
Milestone: [12 Agent panels and MCP](https://github.com/atlowChemi/nakama/milestone/12)

### MCP-P1 · Probe: MCP server session identity

- **Issue:** [#83](https://github.com/atlowChemi/nakama/issues/83)
- **Kind:** probe
- **Stage:** M7
- **Blocked by:** none
- **Build:** Register a throwaway stdio MCP server at user scope in Claude Code (CLI and Desktop) and
  OpenCode. Record its parent process, environment (any session id or socket variables), lifetime
  (one per session or shared), and behaviour when its binary is missing.
- **Touches:** `docs/probes/MCP-P1-session-identity.md`
- **Tests:** Recorded observations.
- **Done when:** The write-up proposes how the server learns its session and gets its per-session token
  (spec question Q10).

### MCP-1 · Panel types and store

- **Issue:** [#84](https://github.com/atlowChemi/nakama/issues/84)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** SCH-4, ING-2
- **Build:** Panel operation types (upsert, rows upsert, rows remove, log append, remove) and the five
  kinds with limits in the schema crate; the `panels` table with owner, staleness and 24-hour
  retention after the owner ends; ownership checks.
- **Touches:** `crates/nakama-schema/**`, `crates/nakama-core/src/panels/**`
- **Tests:** PRD 12 AC-3 to AC-5 at the store level.
- **Done when:** Panel operations apply with ownership and limits enforced.

### MCP-2 · `nakama mcp` server

- **Issue:** [#85](https://github.com/atlowChemi/nakama/issues/85)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** MCP-1, MCP-P1
- **Build:** A stdio MCP server in the helper (rmcp) exposing the six tools with generated input
  schemas, relaying each call over the socket as a request, with the session identity and token
  mechanism from MCP-P1, and a clear error when the app is not running.
- **Touches:** `crates/nakama-helper/src/mcp/**`, `crates/nakama-core/src/panels/**`
- **Tests:** PRD 12 AC-1 and AC-7 with an MCP client test.
- **Done when:** A Claude Code session can create a panel.

### MCP-3 · MCP installer targets

- **Issue:** [#86](https://github.com/atlowChemi/nakama/issues/86)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** MCP-2, INS-2
- **Build:** Register the `nakama` MCP server at user scope in `~/.claude.json` (shown in the Connect
  Claude Code review) and in OpenCode's config, with the PRD 05 rules.
- **Touches:** `crates/nakama-core/src/installer/targets/mcp*`
- **Tests:** Corpus add-then-remove is byte-identical for `~/.claude.json` fixtures, including a
  concurrent rewrite by Claude Code.
- **Done when:** Connect registers the server and Disconnect removes it exactly.

### MCP-4 · Panel rendering and Home section

- **Issue:** [#87](https://github.com/atlowChemi/nakama/issues/87)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** MCP-1, HOM-2, CNV-D1
- **Build:** Components for table (typed columns), kv, progress, log and markdown; the Home Agent
  panels section with "drawn by <session> · <age>" and the stale state.
- **Touches:** `packages/ui/src/panels/**` (generic panel parts, ADR 0002), `apps/desktop/src/screens/home/panels*`
- **Tests:** PRD 12 AC-2; stale rendering; link cells only for https.
- **Done when:** Panels render live on Home.

### MCP-5 · `nakama push`

- **Issue:** [#88](https://github.com/atlowChemi/nakama/issues/88)
- **Kind:** task
- **Stage:** M7
- **Blocked by:** MCP-2
- **Build:** A CLI subcommand that applies panel operations from arguments or stdin JSON, owned by a
  named script owner.
- **Touches:** `crates/nakama-helper/src/push*`
- **Tests:** PRD 12 AC-6 from a shell script.
- **Done when:** Scripts can create and update panels.
