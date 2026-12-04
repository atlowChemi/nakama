# PRD 02: Schema and wire contract

## Goal

One Rust crate, `nakama-schema`, defines every type that crosses a process boundary. JSON Schema
(for validation and MCP tool inputs) and TypeScript (for the UI and the OpenCode plugin) are
generated from it, so no consumer hand-writes a type and the contract cannot drift. The crate also
defines how messages are framed on the Unix socket.

## User stories

- As a producer author (helper, plugin, MCP server), I build messages from generated types and know
  that anything the backend would reject fails my tests too.
- As the backend, I reject malformed input before deserializing it, and never drop an event because
  a field is long.
- As a UI author, I import TypeScript types and typed Tauri commands that always match the backend.
- As a reviewer, I see CI fail when someone changes a Rust type without regenerating the outputs.

## Functional requirements

- **FR-1 Batches.** Producers send batches. A batch holds one or more messages; each message is a
  session event, a usage snapshot or a panel operation (spec: Wire format).
- **FR-2 Session event envelope.** Every session event carries: schema version, a producer-generated
  id (for deduplication), a timestamp with microsecond precision, the session key (source and the source's session id), and
  optionally the agent PID, working directory, project folder (where the agent was started; it
  does not follow `cd`), host session id and host title (the id and title of the host app's
  session that runs the agent, such as Claude Desktop's `local_<uuid>` and its title), parent
  session, and the session's inbox socket path.
  The event body is **nested** under `body` and tagged by `kind` (no `serde(flatten)`).
- **FR-3 Event kinds.** `session.started`, `session.updated`, `session.ended`, `turn.started`,
  `tool.started`, `tool.finished`, `attention.requested` (permission, question with options, or a held message),
  `attention.resolved`, `turn.finished`, `turn.failed`. Body fields per kind follow the hook mapping
  in PRD 04 (title, prompt preview, tool name and one-line summary, question and options, last
  assistant message preview, permission mode, effort, transcript path, plan progress). A
  `tool.finished` may carry the host session the call started (its host session id and title),
  for Claude Desktop's start tools (PRD 04 FR-9a), and `session.started` why the session started
  (`source`: `startup`, `resume` or `clear`).
- **FR-4 Usage snapshots and panel operations.** Their types are added by PRD 10 (usage) and PRD 12
  (panels) in this crate, following the same rules.
- **FR-5 No size-based rejection** (spec question Q30). Validation checks structure, not length.
  The helper truncates only the two preview fields (the prompt preview and the last message
  preview), whose full text stays in the transcript, and the host app's titles (the envelope's
  host title and a started session's title, 200 characters), which come from the environment and
  a tool's input rather than from the agent. Fields the user may act on (a question and its
  options, plan steps, a custom title, tool summaries, a permission request) travel in full. A single 16 MiB
  line cap protects memory; a line over it is rejected and logged loudly. The UI truncates for
  display.
- **FR-6 Validation.** A function validates raw bytes against the generated JSON Schema with the
  `jsonschema` crate and only then deserializes with serde. Errors name the failing path and rule.
  Unknown properties are allowed, so newer producers can add optional fields; unknown tags are
  rejected.
- **FR-7 Generation.** `pnpm codegen` writes: JSON Schema files (schemars), TypeScript types (specta)
  into a workspace package, and typed Tauri commands and events (tauri-specta) into the app. Output
  is committed.
- **FR-8 Drift check.** CI regenerates all outputs and fails if the committed files differ.
- **FR-9 Framing** (spec question Q2). The socket protocol is newline-delimited JSON: one batch per
  line from producer to app. For request and response exchanges (permission decisions in PRD 09, MCP
  relays in PRD 12) the app writes exactly one response line on the same connection. Request and
  response types live in this crate.
- **FR-10 Versioning.** The schema version is an integer. The backend accepts the current version
  and the previous one, and rejects others with an error the producer can log. A producer from a
  newer app version is rejected, not misread.

## Acceptance criteria

- **AC-1** Every event kind round-trips through serde (Rust value to JSON and back) unchanged.
- **AC-2** A line over the 16 MiB cap is rejected without being parsed, and the rejection is logged.
  A payload with long fields (a long question with many options, a large plan, many messages in one
  batch) is accepted.
- **AC-3** A payload with an unknown `kind` or a missing required envelope field is rejected.
- **AC-4** Generated TypeScript for a session event includes both the envelope fields and the
  nested `body` union (proving no fields were dropped by flattening).
- **AC-5** Changing a field in Rust without running `pnpm codegen` fails CI.
- **AC-6** Validation of a typical batch (10 events) takes under 1 ms on the CI runner (a benchmark
  test with a generous threshold, to catch regressions rather than tune).
- **AC-7** A framing test writes several batches on one connection and reads them back as separate
  messages, and a request writes one response line that the client reads.

## Out of scope

- Storing or acting on events (PRD 03).
- Producing events (PRDs 04, 11, 12).
- The exact body fields of usage snapshots and panels (PRDs 10 and 12 add them).

## Dependencies

- PRD 01 (workspace, codegen script slot, CI).

## Untested assumptions it depends on

None. The schema crate, reducer test and round-trip test were validated in the spec's validation
work, and the `jsonschema` crate was benchmarked against the alternative.

## Answered questions

- Q2: framing is newline-delimited JSON with one response line for requests (FR-9).
- Q3: events carry microsecond timestamps; ordering rules live in the reducer (PRD 03, FR-12).
- Q30: no size-based rejection; only a 16 MiB line cap (FR-5).
