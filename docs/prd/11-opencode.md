# PRD 11: OpenCode

## Goal

OpenCode sessions show up in Nakama like Claude Code sessions: live status, attention, the
conversation, and replies, through a small TypeScript plugin and OpenCode's own server API.

## User stories

- As an OpenCode user, my sessions appear on Home and in Agents with the right status.
- As an OpenCode user, a permission request or question in OpenCode makes the session Needs you, and
  I can answer it from Nakama.
- As an OpenCode user, I read the conversation in Nakama and send it a message.

## Functional requirements

- **FR-1 Plugin.** A TypeScript plugin, built from `packages/opencode-plugin` using the generated
  schema types, forwards OpenCode events to Nakama as schema events: `session.created`,
  `session.idle`, `session.error`, `permission.asked`, `permission.replied`, `question.asked`, and
  message and tool updates.
- **FR-2 Mapping.** Session created to `session.started`; message start to `turn.started`; tool start
  and finish to `tool.started` and `tool.finished`; `permission.asked` and `question.asked` to
  `attention.requested`; `permission.replied` to `attention.resolved`; `session.idle` to
  `turn.finished`; `session.error` to `turn.failed`. The exact mapping is confirmed by the probe.
- **FR-3 Minimal capture.** The plugin forwards the same kind of fields as the hook helper (previews,
  tool names, one-line summaries), never tool output or full prompts.
- **FR-4 Never slows OpenCode.** Sending is asynchronous with a short timeout; failures are dropped
  silently.
- **FR-5 Transport.** The plugin writes newline-delimited batches to Nakama's Unix socket directly
  (OpenCode's runtime supports Unix sockets), or, if the probe shows that is unreliable, runs the
  `nakama` helper. Decided by the probe.
- **FR-6 Identity and liveness.** Events carry the OpenCode process PID (for kqueue liveness) and the
  instance's server URL, which Nakama needs for replies, since each instance listens on a random
  port.
- **FR-7 Installer target.** Installs the plugin into OpenCode's global plugins directory, with the
  same preview, backup, tagging and Disconnect rules (PRD 05).
- **FR-8 Conversation.** The conversation view (PRD 08) renders OpenCode sessions from OpenCode's own
  storage or server API (spec question Q23), read on demand and never copied.
- **FR-9 Replies.** Messages and permission answers use OpenCode's server API, which supports both
  directly. Question answers use it too where the API allows.

## Acceptance criteria

- **AC-1** With a mocked OpenCode event bus, each event in FR-1 produces the expected schema event,
  validated against the generated JSON Schema.
- **AC-2** With Nakama stopped, the plugin adds no visible delay to OpenCode (each send gives up
  within its timeout) and logs nothing to the user.
- **AC-3** A real OpenCode session appears on Home within 1 second of starting and becomes Needs you
  on a permission request.
- **AC-4** Allow from Nakama answers an OpenCode permission request; a message from Nakama appears in
  the OpenCode session.
- **AC-5** Install then uninstall leaves OpenCode's config and plugin directory as before.
- **AC-6** Closing OpenCode ends its sessions within 1 second (kqueue on the reported PID).

## Out of scope

- OpenCode usage limits (none in v1).

## Dependencies

- PRD 02 (generated TS types), PRD 03, PRD 05 (installer framework), PRD 08 (conversation view),
  PRD 09 (reply UI).

## Untested assumptions it depends on

- **OpenCode:** plugin events and the reply API; nothing has been run yet.

## Open questions

- Q23 (conversation source for OpenCode).
