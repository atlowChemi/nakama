# Plan 02: Schema and wire contract

PRD: [02 Schema and wire contract](../prd/02-schema-and-wire-contract.md)\
Milestone: [02 Schema and wire contract](https://github.com/atlowChemi/nakama/milestone/2)

### SCH-1 · Session event types and one-way framing

- **Issue:** [#7](https://github.com/atlowChemi/nakama/issues/7)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-1
- **Build:** In `nakama-schema`: `Batch`, the session event envelope (schema version, event id,
  timestamp, session key, optional PID, working directory, project folder, host session id and
  title, parent session, inbox socket path) with a
  nested `body` tagged by `kind` for all ten event kinds; limit constants; newline-delimited framing
  helpers for producer-to-app batches.
- **Touches:** `crates/nakama-schema/**`
- **Tests:** Serde round-trip for every kind; framing test writing several batches on one stream and
  reading them back.
- **Done when:** The crate builds, tests pass, and the types match PRD 02 FR-2 and FR-3.

### SCH-2 · JSON Schema generation and validation

- **Issue:** [#8](https://github.com/atlowChemi/nakama/issues/8)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** SCH-1
- **Build:** schemars derivation with no length, count or size constraints in the generated schema
  (structure only, spec question Q30); a `validate_batch(bytes)` function that checks against the
  generated schema with the `jsonschema` crate, then deserializes; errors that name the failing path
  and rule; version acceptance (current and previous).
- **Touches:** `crates/nakama-schema/**`
- **Tests:** Unknown kind, missing envelope field and unsupported version are each rejected with a
  precise error; a valid batch passes; a long question with many options (and a large plan) validates;
  a benchmark test with a generous threshold.
- **Done when:** PRD 02 AC-2, AC-3 and AC-6 pass.

### SCH-3 · TypeScript generation, `pnpm codegen` and drift check

- **Issue:** [#9](https://github.com/atlowChemi/nakama/issues/9)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** SCH-2, FND-2, FND-3
- **Build:** specta export of schema types to `packages/schema-ts`, tauri-specta export of app
  commands and events, JSON Schema files written to `schema/`, a `pnpm codegen` script that writes
  them all, and a CI step that regenerates and fails on a diff.
- **Touches:** `crates/nakama-schema/**`, `packages/schema-ts/**`, `schema/**`,
  `apps/desktop/src/bindings.ts` (where FND-3 put the tauri-specta output), CI
- **Tests:** A TypeScript type test that a session event has both envelope fields and the nested
  `body` union; the drift check fails on a PR that changes a Rust field without regenerating.
- **Done when:** PRD 02 AC-4 and AC-5 pass.

### SCH-4 · Request and response framing

- **Issue:** [#10](https://github.com/atlowChemi/nakama/issues/10)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** SCH-1
- **Build:** Request and response message types and framing for exchanges where the app answers on
  the same connection: permission decisions (PRD 09) and MCP relays (PRD 12). Follows the answer to
  spec question Q2.
- **Touches:** `crates/nakama-schema/**`
- **Tests:** A request gets exactly one response line; a client that times out closes cleanly; schema
  validation applies to requests.
- **Done when:** PRD 02 AC-7 passes and RPL-1 and MCP-1 can build on it.
