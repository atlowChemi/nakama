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

| Channel              | Mechanism                                                            | Can do                                                              | Cannot do                                                                                   |
| -------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Permission decisions | `PermissionRequest` hook: the helper holds it and returns a decision | Allow or deny one tool call, as you; answer `AskUserQuestion` (Q84) | Wait past Claude Code's hook timeout (one day, set by Nakama)                               |
| Messages             | The session's inbox socket (`CLAUDE_CODE_MESSAGING_SOCKET`)          | Send free text; start a turn if idle, or arrive between tool calls  | Approve anything, change config, or count as typed by you, not even with the token (RPL-P5) |
| Quick replies        | A message whose text is the chosen option                            | Answer Desktop's next-step questions and questions in Claude's text | Press Desktop's own buttons; answer `AskUserQuestion` (RPL-P3)                              |

### Permission decisions

- **FR-1** On `PermissionRequest`, the helper sends the attention event and keeps the connection
  open until the user answers, in Nakama or in the session's own prompt, which RPL-P1 found is
  open the whole time (spec question Q82, answered). The hold also ends when the turn or session
  ends. Nakama adds no cap of its own. Its installed `PermissionRequest` hook entry sets Claude Code's hook timeout to one day (`timeout` 86400), because Claude Code's default would otherwise end the hold at 600 s. That day is a technical ceiling, not a product cap.
- **FR-2** It returns allow, deny or no decision in Claude Code's `PermissionRequest` hook output
  format. No decision, a timeout, or Nakama not running means it returns a neutral output (`{}`),
  never empty output. Prior art reported that permission hooks fail closed on empty stdout; RPL-P1
  found Claude Code 2.1.332 and 2.1.334 treat it like `{}`, but `{}` stays the output. The session then shows its own prompt as if Nakama did not exist.
- **FR-3** Allowing is always for this one call. Nakama never writes permission rules.
- **FR-4** The card shows no remaining time. It says the session is also asking in its own window,
  and resolves when the request is answered in either place or the hold ends.
- **FR-5** If the request is answered in the session itself, the card resolves at once: Claude Code
  stops the waiting helper when the user answers there (RPL-P1), and the helper's connection closes.
  Otherwise it resolves when the next event shows the request is over (the tool finished, the turn
  finished, or a new attention). (How Claude Code reports resolution: spec question Q7.)
- **FR-6** Decisions are available from the Home card, the popover and the conversation, and all
  three reflect the same state.

### Messages

- **FR-7** The inbox socket path comes from the helper's capture (PRD 04, FR-6). Nakama never derives
  the path itself.
- **FR-8** The message line format `{"type":"user","message":{"role":"user","content":"…"}}` lives in
  one module, with a test harness that runs it against an installed Claude Code version (run on each
  new version; not required in CI).
- **FR-9** Nakama posts as an ordinary peer and never sends `CLAUDE_CODE_MESSAGING_TOKEN`. The
  token would not make a reply count as the user's anyway: RPL-P5 found a message with the token,
  in agent-deck's frame or from the session's own child process, arrives as another session's, and
  the agent refuses it as an answer.
- **FR-10** Delivery: a sent message is **Sent**; it becomes **Delivered** when it appears in the
  transcript; Claude's response streams in after it. A message not seen within a timeout shows
  **Not delivered** with the reason when known. (The timeout, the **Waiting** state for a queued message, and
  where Nakama keeps what it sent: spec question Q88.)
- **FR-11** Composer: "Message this session", with the helper text "Arrives as a message from another
  session. It can't approve permissions; use the cards for those." A Desktop route that sends as
  the user, and its helper text, wait on spec question Q90.
- **FR-12** Sessions that bypass permission prompts hold Nakama's messages (RPL-P2): a terminal
  session until the user approves in its own window, a Desktop session until it drops the message
  unseen. A warning before sending is deferred, not part of M3 (spec question Q85, answered). The
  standing rule: Nakama never declares a permission class to get past the hold, never sends an auth
  line or the token, and never uses the peer path to ask for a permission change.
- **FR-13** If the socket is missing or the format stops working, the composer shows "Messaging
  unavailable" and everything else keeps working.
- **FR-16** When a terminal session holds a message for approval, it fires a `permission_prompt`
  reminder with the message "A message from another session needs your approval" and no
  `PermissionRequest` (RPL-P2). Nakama shows it as its own kind of Needs you, never as a
  permission: "A message from another session needs your approval in the session", with no Allow or Deny, since the approval happens in the session, and Open
  conversation. It never joins or keeps open a permission wait. Any other reminder text is treated
  as before. (Spec question Q86, answered.)

### Quick replies

- **FR-14** A question's options (Desktop's `wrap_up` options and `AskUserQuestion` options) are
  buttons on the Home card, the popover and in the conversation. For end-of-turn questions they send
  the option text as a message; for `AskUserQuestion`, see FR-15. Agents refuse such a message as
  the answer and ask again (RPL-P5); answering as the user in Claude Desktop, by pressing its own
  button through Accessibility, is spec question Q90.
- **FR-15** For `AskUserQuestion`, which blocks mid-turn, a peer message does not answer it: it
  queues and arrives after the question closes (RPL-P3, spec question Q8). Nakama answers it through
  its `PermissionRequest` hook instead: allow with `updatedInput` holding the picked option in
  `answers` (spec question Q84, confirmed by RPL-P4). It sends the call's own `tool_input` with only
  `answers` set, since an input the tool rejects is a denial. The card also offers "Other", the
  user's own words, as Claude Code's picker does.

### Not in v1

- Replying to Codex sessions. Any reply path that injects input into a terminal (AppleScript,
  accessibility APIs). For Claude Desktop, RPL-P5 found Accessibility replies work as the user;
  whether to build them is spec question Q90.

## Acceptance criteria

- **AC-1** With a fake backend that answers allow, the helper prints the allow output and exits 0;
  when the backend closes the request with no decision, it prints `{}`; on `SIGTERM` it exits at once
  with no output; with no backend, it prints `{}` and exits at once.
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
- **AC-8** The `rpl-p2` held-message reminder fixture produces a Needs you card with the held-message
  text and no Allow or Deny; with a permission wait open in the same session, that wait is not
  joined.

## Out of scope

- OpenCode replies (PRD 11, through its own server API).
- Writing permission rules, changing session configuration.

## Dependencies

- PRD 02 (request and response framing), PRD 03, PRD 04 (attention events, socket capture), PRD 07
  and PRD 08 (cards and conversation), PRD 06 (popover).

## Untested assumptions it depends on

The first three were tested on 2026-12-03:

- **Permission hold:** Desktop and the terminal show their own prompt at once, during the hold
  ([RPL-P1](../probes/RPL-P1-permission-hold.md)).
- **Messages to bypass-permissions sessions:** held; the terminal reports it, Desktop does not
  ([RPL-P2](../probes/RPL-P2-bypass-messages.md)).
- **A peer message and a pending `AskUserQuestion`:** it queues behind the question and does not
  answer it ([RPL-P3](../probes/RPL-P3-askuserquestion.md)).
- **Answering `AskUserQuestion` through the permission hook:** allow with `updatedInput` holding
  `answers` returns that answer, in both launchers
  ([RPL-P4](../probes/RPL-P4-askuserquestion-hook.md)).
- **Replying as the user** (tested on 2026-12-06): no socket message counts as the user's, token or
  not; in Claude Desktop, Accessibility input does, with no way to tell it from the user's
  ([RPL-P5](../probes/RPL-P5-reply-as-user.md)).

## Open questions

- Q7 (attention resolution and interrupts), Q18 ("Allow once" wording), Q90 (replying as the user
  in Claude Desktop).
- Answered: Q8 (`AskUserQuestion` replies, by RPL-P3), Q82 (the hold time), Q84 (answering
  `AskUserQuestion` through the permission hook, confirmed by RPL-P4), Q85 (messages to sessions that
  skip permission prompts: deferred), Q86 (the held-message reminder: shown, with no Allow or
  Deny).
