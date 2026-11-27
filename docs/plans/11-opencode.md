# Plan 11: OpenCode

PRD: [11 OpenCode](../prd/11-opencode.md)\
Milestone: [11 OpenCode](https://github.com/atlowChemi/nakama/milestone/11)

### OPC-P1 · Probe: OpenCode plugin events and server API

- **Issue:** [#78](https://github.com/atlowChemi/nakama/issues/78)
- **Kind:** probe
- **Stage:** M6
- **Blocked by:** none
- **Build:** With the installed OpenCode, write a throwaway global plugin that logs every event named
  in PRD 11, the process PID and the server URL. Try a Unix socket write from the plugin. Use the
  server API to send a message, answer a permission and a question, and read a session's messages.
  Note where OpenCode stores sessions on disk.
- **Touches:** `docs/probes/OPC-P1-opencode.md`, sanitized fixtures
- **Tests:** Recorded event payloads and API calls.
- **Done when:** The write-up confirms the mapping, the transport (PRD 11 FR-5), the plugin install
  path and the conversation source (spec question Q23).

### OPC-1 · Plugin package

- **Issue:** [#79](https://github.com/atlowChemi/nakama/issues/79)
- **Kind:** task
- **Stage:** M6
- **Blocked by:** OPC-P1, SCH-3
- **Build:** `packages/opencode-plugin` using the generated types: event mapping, minimal capture,
  PID and server URL, asynchronous fire-and-forget transport with a timeout, built to the single file
  OpenCode loads.
- **Touches:** `packages/opencode-plugin/**`
- **Tests:** PRD 11 AC-1 and AC-2 with a mocked event bus.
- **Done when:** A real OpenCode session reports status to Nakama (PRD 11 AC-3, AC-6).

### OPC-2 · OpenCode installer target

- **Issue:** [#80](https://github.com/atlowChemi/nakama/issues/80)
- **Kind:** task
- **Stage:** M6
- **Blocked by:** OPC-1, INS-2
- **Build:** Install the plugin into OpenCode's global plugins folder with the same review, backup,
  tagging, repair and Disconnect rules; detection for onboarding.
- **Touches:** `crates/nakama-core/src/installer/targets/opencode*`
- **Tests:** PRD 11 AC-5.
- **Done when:** OpenCode connects and disconnects from Nakama.

### OPC-3 · OpenCode conversation source

- **Issue:** [#81](https://github.com/atlowChemi/nakama/issues/81)
- **Kind:** task
- **Stage:** M6
- **Blocked by:** OPC-P1, CNV-3
- **Build:** Read OpenCode conversations on demand from the source the probe chose, mapped to the same
  conversation items as Claude transcripts.
- **Touches:** `crates/nakama-core/src/transcript/opencode*`
- **Tests:** Fixture parse tests; nothing stored.
- **Done when:** OpenCode sessions render in the conversation view.

### OPC-4 · OpenCode replies

- **Issue:** [#82](https://github.com/atlowChemi/nakama/issues/82)
- **Kind:** task
- **Stage:** M6
- **Blocked by:** OPC-1, RPL-2, RPL-4
- **Build:** Messages, permission answers and question answers through the instance's server API,
  behind the same UI as Claude Code replies.
- **Touches:** `crates/nakama-core/src/replies/opencode*`
- **Tests:** PRD 11 AC-4 against a recorded API; error state when the instance is gone.
- **Done when:** You can reply to an OpenCode session from Nakama.
