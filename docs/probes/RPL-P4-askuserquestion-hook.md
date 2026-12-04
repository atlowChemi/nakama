# RPL-P4: answering `AskUserQuestion` through the permission hook

- **Date and versions:** 2026-12-04. macOS 26.4.1. Terminal Claude Code 2.1.332. Claude Desktop
  with its bundled Claude Code 2.1.334. The [M3 probe kit](M3-probe-steps.md) from `main`.
- **Issue:** [#248](https://github.com/atlowChemi/nakama/issues/248)
- **Question:** can Nakama answer `AskUserQuestion` from its `PermissionRequest` hook, by allowing
  the call with `updatedInput` = the original `tool_input` plus `answers`? This is spec question
  [Q84](../spec-questions.md#q84--answering-askuserquestion-through-the-permission-hook)'s chosen
  way. And what does a session do when a held permission ends with no decision, the nearest case
  to the hook timing out ([Q82](../spec-questions.md#q82--who-holds-the-permission-hold-time-the-app-or-the-helper))?

## Setup

The owner ran the [follow-up rows](M3-probe-steps.md#follow-up-rows-rpl-p4) in the default
permission mode: P1-8 and Q-6 to Q-9 in two terminal sessions, then all of them in one Desktop
session. Each Q row used the same prompt as RPL-P3 (a colour, with the options Red, Green and
Blue). Before each row, `m3 hold` armed the next `PermissionRequest`:

| Row  | Hold | The hook then printed                                             | The owner                             |
| ---- | ---- | ----------------------------------------------------------------- | ------------------------------------- |
| P1-8 | 20 s | `{}` (a `Bash` permission)                                        | allowed in the session after the `{}` |
| Q-6  | 3 s  | allow, `updatedInput` = `tool_input` + `answers` with Green       | did not touch the question            |
| Q-7  | 3 s  | as Q-6, with Purple, which is not an option                       | did not touch the question            |
| Q-8  | 10 s | as Q-6, with Green                                                | picked Blue during the hold           |
| Q-9  | 3 s  | allow, `updatedInput` = `answers` with Green, without `questions` | did not touch the question            |

A first Q-8 in the terminal ran with no pick, so the hook's Green answered it at 10 s (Q-8a below).

The computer restarted between Q-7 and Q-8. Setup was run again, Q-8 and Q-9 ran in a new terminal
session, and the Desktop session was resumed. A third terminal session was started and got no
prompt; it is not analysed.

**Fixtures.** [`fixtures/rpl-p4/`](fixtures/rpl-p4/): one hook timeline per row and launcher, with
the kit's `hold-start` and `hold-answered` records (the printed decision included), and
`transcript-results.jsonl`, the `tool_result` line of each `AskUserQuestion` call.

**Other hooks in Desktop.** Desktop sessions read the user's own settings, so the maintainer's
installed Nakama hooks ran beside the probe's there, its `PermissionRequest` entry included. The
terminal sessions used the probe's own config folder and ran only the probe's hooks. Whether the
Nakama app was running, and which build, was not recorded. Every Desktop decision below matches
the probe hook's output, taking effect within 20 ms of it, or the owner's own answer, except Q-9
(see there).

## Observations

### P1-8: a hold that ends with no decision

Both launchers showed their own permission prompt from the start: the usual `Notification`
(`permission_prompt`) reminder fired 6.0 s into the hold ("Claude needs your permission", and in
Desktop "Claude needs your permission to use Bash"). The hook printed `{}` at 20 s. The prompt
stayed open and usable, and nothing else happened until the owner answered: Yes in the terminal
45 s later, Allow in Desktop 7 s later. The command then ran, and the `tool_result` records the
owner's answer (`permissionDecision.source: "user_temporary"`, `grantScope: "once"`).

### Q-6: an offered option

In both launchers the question closed by itself when the hook answered at 3 s, and Claude got
Green. `PostToolUse` fired 0.12 s after the hook's output, with `answers` in both `tool_input` and
`tool_response`. The transcript has a `hook_permission_decision` attachment (`decision: "allow"`),
and the `tool_result` says the hook decided (`permissionDecision.source: "hook"`). The terminal
showed "Allowed by PermissionRequest hook"; Desktop's question card showed the answer. What the
model read is Claude Code's usual text for an answered question:

> Your questions have been answered: "Which color do you prefer?"="Green". You can now continue
> with these answers in mind.

### Q-7: a label that is not an option

Claude Code took Purple as a free answer, the way its own picker takes a typed answer. Nothing
refused it. The tool returned it word for word, with different wording for the model: "The user
answered: … Read the answers carefully — they may request clarification, changes, or that you not
proceed — and follow what they actually say." In the terminal Claude said Purple was not one of
the options; in Desktop it said the user had typed it in.

### Q-8: the user answers in the session during the hold

| Run          | Hook          | Owner's pick                  | Claude got | Hook after the pick                      |
| ------------ | ------------- | ----------------------------- | ---------- | ---------------------------------------- |
| Q-8a, term.  | Green at 10 s | none                          | Green      | (answered it)                            |
| Q-8b, term.  | Green at 10 s | Blue at 6.3 s (`PostToolUse`) | Blue       | ran on; printed Green 2.4 s after `Stop` |
| Q-8, Desktop | Green at 10 s | Blue at 5.9 s (`PostToolUse`) | Blue       | ran on; printed Green 3.1 s after `Stop` |

The owner's answer won, and `PostToolUse` fired at once with it
(`permissionDecision.source: "user_temporary"`, and no `hook_permission_decision` attachment).
**The hook got no signal and no hang-up**: it ran to the end of its hold and printed Green, which
Claude Code ignored. A tool permission answered in the session ends the hook with `SIGTERM`
([RPL-P1](RPL-P1-permission-hold.md)); an answered `AskUserQuestion` does not. (The owner's first
note for Q-8 reported a signal at 5.1 s; it was the hold's 5-second tick, as a later note
corrected.) In Q-8a the 6-second `permission_prompt` reminder fired during the hold, as for a
permission.

### Q-9: `answers` without `questions`

The `updatedInput` failed the tool's schema check, and Claude Code counted it as a **denial**:

> PermissionRequest hook for AskUserQuestion returned updatedInput that failed schema validation:
> AskUserQuestion failed due to the following issue: The required parameter `questions` is missing

The `tool_result` has `is_error: true`, `permissionDecision: {decision: "reject", source: "hook"}`
and `toolDenialKind: "permission-rule"`, with a `hook_permission_decision` attachment
(`decision: "deny"`). No `PostToolUse` or `PostToolUseFailure` fired. Claude told the owner it
could not ask, and the turn ended. The terminal showed "Denied by PermissionRequest hook";
Desktop showed the question as blocked ("Asking 'Color' Blocked").

**Timing differed.** In the terminal the denial followed the hook's output by 14 ms. In Desktop it
came 11.7 s after it. Meanwhile the question was still open: the 6-second reminder ("Claude needs
your permission to use AskUserQuestion") fired 3 s after the hook's output. The capture does not
show what ended the wait. One possible reason is the other `PermissionRequest` hook Desktop was
running (see Setup). It does not change the result.

## Answer

- **Q84 is confirmed in both launchers.** Allowing `AskUserQuestion`'s `PermissionRequest` with
  `updatedInput` = the call's own `tool_input` plus `answers` (`{"<question text>": "<label>"}`)
  answers the question: it closes at once, Claude gets the answer, `PostToolUse` fires, and the
  transcript says the hook decided.
- **The input must be the whole original input.** An input the tool's schema rejects is a denial,
  not "no decision": the question is lost and Claude says it cannot ask. Nakama sends the original
  `tool_input` with only `answers` set, or `{}`.
- **Any string is an answer.** A label that is not an option is taken as the user's own words.
  Decided by the user on 2026-12-04: Nakama offers an "Other" answer in the user's own words, as
  Claude Code's own picker does, and a clicked option must be one the question offers
  ([#258](https://github.com/atlowChemi/nakama/pull/258)).
- **Answering in the session does not stop the hook.** The user's answer wins, and Claude Code
  ignores the hook's later output, but the hook is not told. Nakama must close a held question
  itself, from the session's next event for it (`PostToolUse`, `PostToolUseFailure`, `Stop` or the
  next `UserPromptSubmit`), and end the helper's wait. Otherwise the helper holds until the hook
  timeout, a day (Q82).
- **A hold that ends with `{}` leaves the session's own prompt in charge** (Q82): it stays open and
  usable, and the user's answer there decides. A hook timeout discards the hook's output, which is
  the same "no decision", so it most likely does the same; the timeout itself was not tested.

## Consequences

- **RPL-5 and [#258](https://github.com/atlowChemi/nakama/pull/258):** the helper holds
  `AskUserQuestion`'s `PermissionRequest` and answers with allow and `updatedInput` = the original
  `tool_input` with `answers` set, keyed by the question's text; for anything else it prints `{}`.
  The app ends the hold when the call's `PostToolUse` or `PostToolUseFailure`, `Stop`, or the next
  `UserPromptSubmit` arrives, and the helper then prints `{}`. "Other" sends the user's words as
  typed.
- **RPL-2 and PRD 09 FR-15:** RPL-P4 no longer blocks them. An `AskUserQuestion` card offers its
  options and Other, never Allow or Deny, and says the session is also asking.
- **RPL-1 and Q82:** confirmed: when the hold ends with no decision, the session's prompt carries
  on. A held question has no `SIGTERM` to rely on, unlike a held permission.
- **CNV-3:** an answer taken from the hook reads `permissionDecision.source: "hook"`, and the
  conversation can say Nakama answered it. A free answer comes back with the "The user answered: …"
  wording.
- **Not tested:** multi-select questions, several questions in one call, a hook timeout itself,
  and a late answer from Nakama racing the user's pick (the user's always came first here).
