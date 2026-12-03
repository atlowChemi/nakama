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

| Channel              | Mechanism                                                            | Can do                                                              | Cannot do                                                      |
| -------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------- | -------------------------------------------------------------- |
| Permission decisions | `PermissionRequest` hook: the helper holds it and returns a decision | Allow or deny one tool call, as you                                 | Wait indefinitely; after the hold it hands back to the session |
| Messages             | The session's inbox socket (`CLAUDE_CODE_MESSAGING_SOCKET`)          | Send free text; start a turn if idle, or arrive between tool calls  | Approve anything, change config, or count as typed by you      |
| Quick replies        | A message whose text is the chosen option                            | Answer Desktop's next-step questions and questions in Claude's text | Press Desktop's own buttons; answer `AskUserQuestion` (RPL-P3) |

### Permission decisions

- **FR-1** On `PermissionRequest`, the helper sends the attention event and keeps the connection
  open, waiting for a decision for the hold time. RPL-P1 found the session shows its own prompt during
  the hold, so how long to hold, and where it is set, is spec question Q82 (proposed: until the
  user answers in Nakama or in the session, up to a cap).
- **FR-2** It returns allow, deny or no decision in Claude Code's `PermissionRequest` hook output
  format. No decision, a timeout, or Nakama not running means it returns a neutral output (`{}`),
  never empty output. Prior art reported that permission hooks fail closed on empty stdout; RPL-P1
  found Claude Code 2.1.332 and 2.1.334 treat it like `{}`, but `{}` stays the output. The session then shows its own prompt as if Nakama did not exist.
- **FR-3** Allowing is always for this one call. Nakama never writes permission rules.
- **FR-4** The card shows the remaining hold time. After the hold, the card says the session is now
  asking in its own window, and its buttons are disabled.
- **FR-5** If the request is answered in the session itself, the card resolves when the next event
  shows it, or at once when Claude Code stops the waiting helper, which it does when the user
  answers there (RPL-P1) (tool finished, turn finished, or a new attention). (How Claude Code reports resolution:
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
- **FR-12** For sessions that bypass permission prompts, the composer warns before sending
  (RPL-P2, spec question Q85). A terminal session holds the message until it is approved in its own
  window; the message then shows **Held for approval in the session**. A Desktop session cannot ask,
  and drops the message unseen when it expires. Nakama never declares a permission class to get
  past the hold.
- **FR-13** If the socket is missing or the format stops working, the composer shows "Messaging
  unavailable" and everything else keeps working.

### Quick replies

- **FR-14** A question's options (Desktop's `wrap_up` options and `AskUserQuestion` options) are
  buttons that send the option text as a message. They appear on the Home card, the popover and in
  the conversation.
- **FR-15** For `AskUserQuestion`, which blocks mid-turn, a peer message does not answer it: it
  queues and arrives after the question closes (RPL-P3, spec question Q8). The card says to answer in
  the session, and offers Open conversation. Answering it through the permission hook instead is
  spec question Q84.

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

All three were tested on 2026-12-03:

- **Permission hold:** Desktop and the terminal show their own prompt at once, during the hold
  ([RPL-P1](../probes/RPL-P1-permission-hold.md)).
- **Messages to bypass-permissions sessions:** held; the terminal reports it, Desktop does not
  ([RPL-P2](../probes/RPL-P2-bypass-messages.md)).
- **A peer message and a pending `AskUserQuestion`:** it queues behind the question and does not
  answer it ([RPL-P3](../probes/RPL-P3-askuserquestion.md)).

## Open questions

- Q7 (attention resolution and interrupts), Q8 (`AskUserQuestion` replies, answered by RPL-P3),
  Q18 ("Allow once" wording), Q82 (the hold time), Q84 (answering `AskUserQuestion` through the
  permission hook), Q85 (messages to sessions that skip permission prompts), Q86 (the held-message
  reminder).
