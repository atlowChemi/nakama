# RPL-P3: answering `AskUserQuestion` with a message

- **Date and versions:** 2026-12-03. macOS 26.4.1. Terminal Claude Code 2.1.332. Claude Desktop
  with its bundled Claude Code 2.1.334 (Agent SDK 0.3.334). Nakama `main` at `e5db9e5`, with the
  [M3 probe kit](M3-probe-steps.md).
- **Issue:** [#59](https://github.com/atlowChemi/nakama/issues/59)
- **Question:** while a session waits on `AskUserQuestion`, does a peer message with one option's
  text answer the question, queue behind it, or get lost? This decides spec question
  [Q8](../spec-questions.md#q8--quick-replies-to-askuserquestion) for RPL-5.

## Setup

The owner ran rows Q-1 to Q-5 of the [M3 probe steps](M3-probe-steps.md), in the default
permission mode. Each row asked the session to use `AskUserQuestion` with three options (a colour,
then a size). While the question was open, `m3 send` posted one option's text (`green`, then
`medium`) to the session's inbox as an ordinary peer. The owner then answered in the session.

| Row      | Session      | Message sent | Then the owner… |
| -------- | ------------ | ------------ | --------------- |
| Q-1..Q-3 | T1, terminal | `green`      | picked Blue     |
| Q-4      | T1, terminal | `medium`     | pressed Esc     |
| Q-5a     | D1, Desktop  | `green`      | picked Blue     |
| Q-5b     | D1, Desktop  | `medium`     | chose Skipped   |

**Fixtures.** [`fixtures/rpl-p3/`](fixtures/rpl-p3/), one file per row and launcher, with the
probe's `probe: "inbox-sent"` lines.

## Observations

**The message never answered the question.** In all four rows the question stayed open until the owner
answered it, with the message shown as queued. The message was queued (the transcript's
`queue-operation` `enqueue` at the send) and delivered in the same turn right after the tool call
closed: `UserPromptSubmit` with the raw text 0.1 s after `PostToolUse` (picked an option, Skipped),
or just after the call's rejection (Esc). Claude kept the owner's answer and treated the message as
a note from another session. After Esc it set the message aside, since the owner had dismissed the
question.

**Hooks for one question.** Times are seconds from `PreToolUse`.

| Hook                | Terminal                            | Desktop                                                    |
| ------------------- | ----------------------------------- | ---------------------------------------------------------- |
| `PreToolUse`        | 0                                   | 0                                                          |
| `PermissionRequest` | 0.1, same `tool_input`              | 0.1, same `tool_input`                                     |
| `Notification`      | 6.1, "Claude needs your permission" | 6.1, "Claude needs your permission to use AskUserQuestion" |
| Picked an option    | `PostToolUse` with `answers`        | `PostToolUse` with `answers`                               |
| Esc / Skipped       | Esc: no `Post*` hook at all         | Skipped: `PostToolUse`, answer `"[No preference]"`         |

The probe's `PermissionRequest` printed `{}` at once (no hold was armed), and the question showed as
usual.

**Payloads.** `PreToolUse` and `PermissionRequest` carry the question only:

```json
{
  "questions": [
    {
      "question": "Which color do you prefer?",
      "header": "Color",
      "multiSelect": false,
      "options": [
        { "label": "Red", "description": "The color red" },
        { "label": "Green", "description": "The color green" },
        { "label": "Blue", "description": "The color blue" }
      ]
    }
  ]
}
```

`PostToolUse` adds the answer, keyed by the question's text, to both `tool_input` and
`tool_response`: `"answers": {"Which color do you prefer?": "Blue"}`. The terminal also adds
`"annotations": {}`; Desktop does not. Desktop's Skipped is an answer like any other, with the label
`"[No preference]"`. The terminal's Esc is a rejected call: its transcript has a `tool_result` with
`toolDenialKind: "user-rejected"` and no hook fires (as in HKH-P1b).

## Answer

- **A message does not answer `AskUserQuestion`** in either launcher. It queues behind the open
  question and arrives, in the same turn, after the user has answered or dismissed it. It is not
  lost, but it comes too late to be the answer, and Claude reads it as a peer's note.
- **Q8:** quick replies by message apply only to questions asked at the end of a turn (Desktop's
  `wrap_up` options, or a question in Claude's text). For `AskUserQuestion` the card says to answer
  in the session (PRD 09 FR-15).
- **The chosen route:** answer the question through the `PermissionRequest` hook that fires for
  it. The documented allow decision takes `updatedInput`, which replaces the tool's input; an input
  that already holds `answers` (the shape `PostToolUse` shows) may make the tool return that answer
  without asking. Spec question
  [Q84](../spec-questions.md#q84--answering-askuserquestion-through-the-permission-hook) is
  answered (2026-12-03): this is the way, still to be confirmed by probe RPL-P4 (rows Q-6 to Q-9 of
  the [M3 steps](M3-probe-steps.md), not run yet). RPL-1 still prints `{}` at once for
  `AskUserQuestion`; holding and answering it is added after RPL-P4, by RPL-5.

## Consequences

- **RPL-5 and PRD 09 FR-14, FR-15:** quick replies send messages only for end-of-turn questions.
  An `AskUserQuestion` card's options answer through the permission hook. RPL-2 and RPL-5 are
  blocked by RPL-P4; if it rejects the route, the card shows the options with "Answer in the
  session" and Open conversation instead.
- **RPL-4:** a message sent while a question is open shows **Sent** until it is delivered after the
  question closes. The composer can say so when the session is waiting on `AskUserQuestion`: "The
  session is waiting on a question. Your message arrives after it is answered."
- **Q7 and HKH-3:** a pending question closes on its call's `PostToolUse` in Desktop (Skipped
  included), but the terminal's Esc fires nothing. The next event of the session (a
  `UserPromptSubmit`, as the queued message's was here, or `Stop`) must close it, as Q7's rule 1
  already does.
- **CNV-3:** a Skipped answer reads `"[No preference]"`; show it as "Skipped", not as an option.
