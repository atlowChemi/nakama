# PRD 08: Conversation view

## Goal

The Agents screen lets you read any session's full conversation, live, next to a list of every
session and a details rail, without Nakama ever copying a transcript into its database.

## User stories

- As a developer, I filter my sessions by status and pick one.
- As a developer, I read what I asked, what Claude said, and which tools it ran, with tool calls
  collapsed to one line until I expand them.
- As a developer, the conversation keeps updating while I read it.
- As a developer, I see the session's details: status, launching app, directory, mode, effort,
  process, start time, plan progress, tokens and cost.
- As a developer, I open the transcript file in Finder.

## Functional requirements

### Session list

- **FR-1** Filter chips All, Needs you, Working and Idle, each with a count, and a live count ("9
  live"). Rows show the status dot, title, time, status label with project and launching app, and a
  one-line preview (the ask, the current tool, or the last message).
- **FR-2** The selected session is highlighted and reflected in the route.
- **FR-2a Unread.** An Unread filter chip with its count; unread rows are marked; opening a session's
  conversation marks it seen, and a "Mark as read" action covers replies read elsewhere (PRD 03,
  FR-18b). Rows and the header show the tool when it is not Claude Code.

### Conversation

- **FR-3** The conversation is read from the session's `transcript_path`, in place, only while it is
  open. Nothing from it is written to Nakama's database.
- **FR-4** The transcript parser lives in one module. It recognizes the line types found by the
  transcript probe and skips lines it does not recognize instead of failing.
- **FR-5** Rendering: your prompts; Claude's messages as sanitized markdown (no raw HTML, no scripts;
  links open in the browser); tool calls collapsed to one line (tool, command or path, duration) that
  expand to their output; messages sent from Nakama marked "Sent from Nakama" with their delivery
  state (PRD 09); and the pending question or permission inline ("Claude is asking") with its actions.
- **FR-6** While open, the file is watched and new lines appear as they are written, following the
  bottom unless the user has scrolled up.
- **FR-7** Long conversations stay smooth: lines are parsed incrementally and the list is virtualized.
- **FR-8** If the transcript is missing or unreadable, the view says so and still shows the details
  rail.
- **FR-8a Rendering independent of the event source (V2 preparation).** The conversation components
  render a stream of conversation items and do not know where the items come from. The transcript
  reader (FR-3, FR-4) is one producer of that stream; the spec's
  [V2 direction](../spec.md#v2-direction) adds an owned session's live stream as another (Q60,
  Q61). This changes no v1 behaviour.

### Header and details rail

- **FR-9** Header: session title, project, launching app and mode, and the status pill with time in
  status.
- **FR-10** Rail: state and time in it, launched by, directory, mode and effort, process (PID and
  alive or exited), start time; the agent's plan with progress ("Plan · step 2 of 4", from PRD 04
  FR-9); session tokens and API-equivalent cost (from PRD 10); and "Reveal transcript in Finder".

## Acceptance criteria

- **AC-1** Parser tests over sanitized CLI and Desktop transcript fixtures render prompts, assistant
  messages and tool calls in order; an unknown line type is skipped and counted, not fatal.
- **AC-2** Appending a line to a watched fixture file shows it in the view within 1 second.
- **AC-3** A 50,000-line transcript opens in under 2 seconds and scrolls smoothly (automated parse
  time test, plus a manual scroll check recorded once).
- **AC-4** An assistant message containing `<script>` or `<img onerror>` renders as text, with no
  script execution.
- **AC-5** Filter chip counts match the session list for a fixture set.
- **AC-6** No transcript content appears in the SQLite file after opening a conversation (a test
  scans the database for a marker string from the fixture).
- **AC-7** "Reveal transcript in Finder" selects the file in Finder.

## Out of scope

- Sending messages and answering (PRD 09); token and cost computation (PRD 10).
- OpenCode conversations (PRD 11 provides their source; this view renders them).

## Dependencies

- PRD 03 (sessions, transcript path), PRD 04 (plan progress), PRD 06 (shell).

## Untested assumptions it depends on

- **Transcripts:** which line types Desktop writes, and whether they differ from the CLI's. Sample
  real lines before writing the parser.

## Open options

- **Markdown rendering:** a small CommonMark parser in the UI with an allowlist sanitizer, or parsing
  to an AST in Rust and sending structured nodes to the UI, so no HTML string ever exists. The second
  is stricter and can be shared with panel markdown (PRD 12); the first is less work. Decide with the
  UI framework ADR.

## Open questions

- Q17 (the design says "Sent from the dashboard"; proposed "Sent from Nakama").
- V2, not blocking: Q60, Q61 (owned sessions, the second source FR-8a allows for).

## Design references

Design canvas: Agents (dark and light).
