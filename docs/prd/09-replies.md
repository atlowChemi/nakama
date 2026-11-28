# PRD 09: Replies

## Goal

You act on a session from Nakama: allow or deny a tool call, pick an answer to a question, or send a
message. Each reply channel does exactly what it can and is labelled honestly where it differs from
acting in the session itself.

## User stories

- As a developer, I allow or deny a pending tool call from Home, the menu bar popover or the
  conversation, and the session continues as if I had answered in it.
- As a developer, I answer a question with one of the agent's own options in one click.
- As a developer, I send a free-text message to a session and see when it was delivered.
- As a developer, I am told clearly when a reply cannot work: messaging is unavailable, the session
  bypasses permission prompts, or Nakama could not hold a permission request.

## Functional requirements

### Channels (spec: Replying to agents)

| Channel              | Mechanism                                                        | Can do                                                                  | Cannot do                                                     |
| -------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------- | ------------------------------------------------------------- |
| Permission decisions | `PermissionRequest` hook: the helper holds it and returns a decision | Allow or deny one tool call, as you                                     | Wait indefinitely; after the hold it hands back to the session |
| Messages             | The session's inbox socket (`CLAUDE_CODE_MESSAGING_SOCKET`)      | Send free text; start a turn if idle, or arrive between tool calls     | Approve anything, change config, or count as typed by you     |
| Quick replies        | A message whose text is the chosen option                        | Answer Desktop's next-step questions and `AskUserQuestion` prompts     | Press Desktop's own buttons                                   |

### Permission decisions

- **FR-1** On `PermissionRequest`, the helper sends the attention event and keeps the connection
  open, waiting for a decision for the hold time (default 20 seconds, configurable in Settings; the
  default is set by the permission hold probe).
- **FR-2** It returns allow, deny or no decision in Claude Code's `PermissionRequest` hook output
  format. No decision, a timeout, or Nakama not running means it returns a neutral output (`{}`),
  never empty output: prior art reports that permission hooks fail closed on empty stdout (to confirm
  in RPL-P1). The session then shows its own prompt as if Nakama did not exist.
- **FR-3** Allowing is always for this one call. Nakama never writes permission rules.
- **FR-4** The card shows the remaining hold time. After the hold, the card says the session is now
  asking in its own window, and its buttons are disabled.
- **FR-5** If the request is answered in the session itself, the card resolves when the next event
  shows it (tool finished, turn finished, or a new attention). (How Claude Code reports resolution:
  spec question Q7.)
- **FR-6** Decisions are available from the Home card, the popover and the conversation, and all
  three reflect the same state.

### Messages

- **FR-7** The inbox socket path comes from the helper's capture (PRD 04, FR-6). Nakama never derives
  the path itself.
- **FR-8** The message line format `{"type":"user","message":{"role":"user","content":"…"}}` lives in
  one module, with a test harness that runs it against an installed Claude Code version (run on each
  new version; not required in CI).
- **FR-9** Nakama posts as an ordinary peer and never sends `CLAUDE_CODE_MESSAGING_TOKEN`.
- **FR-10** Delivery: a sent message is **Sent**; it becomes **Delivered** when it appears in the
  transcript; Claude's response streams in after it. A message not seen within a timeout shows
  **Not delivered** with the reason when known.
- **FR-11** Composer: "Message this session", with the helper text "Arrives as a message from another
  session. It can't approve permissions; use the cards for those."
- **FR-12** For sessions that bypass permission prompts, the composer warns that peer messages are
  held for approval and may expire, according to the probe's findings.
- **FR-13** If the socket is missing or the format stops working, the composer shows "Messaging
  unavailable" and everything else keeps working.

### Quick replies

- **FR-14** A question's options (Desktop's `wrap_up` options and `AskUserQuestion` options) are
  buttons that send the option text as a message. They appear on the Home card, the popover and in
  the conversation.
- **FR-15** For `AskUserQuestion`, which blocks mid-turn, quick replies are enabled only if the probe
  shows a peer message answers it (spec question Q8). Otherwise the card says to answer in the
  session, and offers Open conversation.

### Not in v1

- Replying to Codex sessions. Any reply path that injects input into a terminal (AppleScript,
  accessibility APIs).

## Acceptance criteria

- **AC-1** With a fake backend that answers allow, the helper prints the allow output and exits 0
  within the hold; with no answer, it prints `{}` after the hold; with no backend, it prints `{}` and
  exits at once.
- **AC-2** In a real Claude Code session using the default permission mode, Allow once from Nakama
  runs the tool and Deny blocks it, and no permission rule is written to any settings file.
- **AC-3** A message sent to an idle Desktop session starts a turn; the message goes from Sent to
  Delivered within 2 seconds of appearing in the transcript.
- **AC-4** The posted line never contains the messaging token (unit test on the module).
- **AC-5** With the inbox socket removed, the composer shows Messaging unavailable and permission
  cards still work.
- **AC-6** Clicking a Desktop question option sends exactly that text and the session leaves Needs
  you when the new turn starts.
- **AC-7** A decision made in the session's own prompt resolves the Nakama card without user action.

## Out of scope

- OpenCode replies (PRD 11, through its own server API).
- Writing permission rules, changing session configuration.

## Dependencies

- PRD 02 (request and response framing), PRD 03, PRD 04 (attention events, socket capture), PRD 07
  and PRD 08 (cards and conversation), PRD 06 (popover).

## Untested assumptions it depends on

- **Permission hold:** while a `PermissionRequest` hook waits, does Desktop show its own prompt, or
  only after the hook returns? Decides the default hold time.
- **Messages to bypass-permissions sessions:** are they held, and can Nakama tell that they were?
- Not in the spec's list, but needed: does a peer message answer a pending `AskUserQuestion`, or
  queue behind it (spec question Q8)?

## Open questions

- Q7 (attention resolution and interrupts), Q8 (`AskUserQuestion` replies),
  Q18 ("Allow once" wording).
