# RPL-P1: permission hold

- **Date and versions:** 2026-12-03. macOS 26.4.1. Terminal Claude Code 2.1.332. Claude Desktop
  with its bundled Claude Code 2.1.334 (Agent SDK 0.3.334). Nakama `main` at `e5db9e5`, with the
  [M3 probe kit](M3-probe-steps.md).
- **Issue:** [#57](https://github.com/atlowChemi/nakama/issues/57)
- **Question:** while a `PermissionRequest` hook waits, does the session show its own prompt during
  the hold or only after? What happens when the user answers in the session during the hold?
  Which decision output is honoured? Does empty stdout fail closed, compared with `{}`?

## Setup

The owner ran the [M3 probe steps](M3-probe-steps.md) (rows P1-1 to P1-7 and P1-D1 to P1-D6) in
one sitting. The kit's hook was installed for 14 events. For `PermissionRequest` it printed `{}` at
once, unless `m3 hold SECONDS ANSWER` had armed it for the next `Bash` request; then it waited and
printed the armed answer. Each row asked the session to `touch` a new file, so every request was a
`Bash` permission in the default permission mode.

| Label | Launcher | Mode    | Rows           |
| ----- | -------- | ------- | -------------- |
| T1    | terminal | default | P1-1 to P1-7   |
| D1    | Desktop  | default | P1-D1 to P1-D6 |

Both sessions started in `auto` mode, not `default`, although nothing in the probe's settings asked
for it. The owner switched each one by hand before the first row (see the
[steps' notes](M3-probe-steps.md#notes-from-the-run)).

**Fixtures.** [`fixtures/rpl-p1/`](fixtures/rpl-p1/), one file per row. Besides hook runs they hold
the probe's own hold lines (`probe: "hold-start"`, `"hold-answered"` with the exact output printed,
`"hold-signal"`), described in [`fixtures/README.md`](fixtures/README.md).

## Observations

Times are seconds from the `PermissionRequest`.

| Row   | Launcher | Hold, answer                  | During the hold                                  | Hooks after                                                 |
| ----- | -------- | ----------------------------- | ------------------------------------------------ | ----------------------------------------------------------- |
| P1-1  | terminal | 5 s, allow                    | Prompt shown at once, closed at 5 s              | `PostToolUse` 5.8, `Stop` 7.2                               |
| P1-2  | terminal | 20 s, deny with a message     | Prompt shown at once; reminder at 6.0            | `Stop` 22.0; no `Post*`                                     |
| P1-3  | terminal | 60 s, allow                   | Prompt shown for the whole hold; reminder at 6.0 | `PostToolUse` 60.2, `Stop` 61.4                             |
| P1-4  | terminal | 60 s, allow; owner chose No   | Owner answered at about 10 s                     | Hook killed (`SIGTERM`) at 12.6; no `Post*`, no `Stop`      |
| P1-5  | terminal | none, empty stdout            | Normal prompt; reminder at 6.0                   | Owner chose Yes: `PostToolUse` 34.0, `Stop` 35.9            |
| P1-6  | terminal | none, `{}`                    | Normal prompt; reminder at 6.0                   | Owner chose Yes: `PostToolUse` 8.2, `Stop` 9.1              |
| P1-7  | terminal | 3 s, deny with `interrupt`    | Prompt shown at once                             | Turn stopped ("Interrupted"); no `Stop`; `idle_prompt` 63.1 |
| P1-D1 | Desktop  | 5 s, allow                    | Card shown at once, dismissed at 5 s             | `PostToolUse` 5.8, `Stop` 16.7                              |
| P1-D2 | Desktop  | 20 s, deny with a message     | Card shown at once; reminder at 6.0              | `Stop` 25.8; no `Post*` for the call                        |
| P1-D3 | Desktop  | 60 s, allow                   | Card shown for the whole hold; reminder at 6.0   | `PostToolUse` 60.2, `Stop` 64.3                             |
| P1-D4 | Desktop  | 60 s, allow; owner chose Deny | Owner answered at about 10 s                     | Hook killed (`SIGTERM`) at 11.4; no `Post*`, no `Stop`      |
| P1-D5 | Desktop  | none, empty stdout            | Normal card                                      | Owner allowed: `PostToolUse` 4.3, `Stop` 9.5                |
| P1-D6 | Desktop  | none, `{}`                    | Normal card                                      | Owner allowed: `PostToolUse` 2.1, `Stop` 5.8                |

"Reminder" is `Notification` (`permission_prompt`), 6.0 s after the request whenever the prompt was
still open then (as in HKH-P1). Its `message` is "Claude needs your permission" in the terminal and
"Claude needs your permission to use Bash" in Desktop. Desktop's later `PostToolUse` lines and the
gap before `Stop` are its own `wrap_up` and `update_plan` calls.

**The prompt does not wait for the hook.** In both launchers the session shows its own permission
prompt as soon as the request is made, and keeps it usable for the whole hold. The hook's answer
closes it: allow runs the tool, deny shows the denial. Holding therefore never hides the prompt
from someone at the session.

**Answering in the session ends the hold.** When the owner answered in the session during a hold
(P1-4, P1-D4), Claude Code sent the hook `SIGTERM` within about 2 s and went on with the owner's
answer. The hook's later output, had there been any, would have been ignored: the first answer wins.
No hook reports the owner's answer, and when the owner denies, neither `Post*` nor `Stop` fires
(HKH-P1). A hook's deny is different: the denied call fires no `Post*`, but the turn goes on and
ends with `Stop` (P1-2, P1-D2).

**The honoured output.** The documented decision object works in both launchers, printed to stdout
with exit 0:

```json
{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}}
{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "deny", "message": "…"}}}
{"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "deny", "message": "…", "interrupt": true}}}
```

- Allow ran the tool once. The output carried no `updatedPermissions`, so it asked for no rule.
- Deny showed the `message` to Claude, which quoted it and did not retry. Desktop's reply said a hook
  had denied the call.
- Deny with `interrupt: true` stopped the turn, as the user's own interrupt does: no `Stop` hook.

**Empty stdout does not fail closed.** Empty stdout and `{}` behaved the same in both launchers: no
decision, and the normal prompt. The prior-art report that permission hooks fail closed on empty
stdout does not hold for these versions.

**What the transcript records.** The call's `tool_result` line carries who decided
([CNV-P1](CNV-P1-transcripts.md#who-decided-a-tool-call)): `permissionDecision.source` is `hook`
for the hook's allow or deny, `user_temporary` for the user's "allow once", and `config` for a rule
or the mode. A hook's deny has `toolDenialKind: "permission-rule"` and the result text
`Error: <message>`; the user's has `toolDenialKind: "user-rejected"`. An
`attachment` of type `hook_permission_decision` records the hook's decision too.

## Answer

- **Prompt during the hold:** shown at once, in both launchers, and usable throughout.
- **User answers in the session:** the hook is killed with `SIGTERM` within about 2 s and the
  user's answer stands.
- **Output format:** the documented `hookSpecificOutput.decision` object, as above, is honoured.
- **Empty stdout:** the same as `{}`, no decision. Nakama still prints `{}` (PRD 09 FR-2).
- **Default hold time:** the hold no longer costs the user anything, so the question is not how
  short to make it. Spec question [Q82](../spec-questions.md#q82--who-holds-the-permission-hold-time-the-app-or-the-helper)
  is answered (2026-12-03): hold until the user answers in Nakama or in the session. Nakama adds
  no cap of its own. Its installed `PermissionRequest` entry sets Claude Code's hook timeout to one
  day, because the default (600 s for a command hook) would otherwise end the hold; that day is a
  technical ceiling, not a product cap. When it passes, Claude Code discards the hook's output (documented), so it makes no
  decision and the session most likely goes on asking in its own prompt.

Not tested here: a hold that ends with `{}` after waiting (only `{}` at once was tried), and holds
longer than 60 s. [RPL-P4](RPL-P4-askuserquestion-hook.md) row P1-8 later tested the first: after
a 20 s hold that ended with `{}`, the session's prompt stayed open and usable in both launchers.

## Consequences

- **RPL-1:** the helper holds until the app answers, the user answers in the session, the turn
  ends, or the hook timeout passes. Its `PermissionRequest` entry sets `timeout` to one day, and
  the app's ceiling on a request's wait (`MAX_REQUEST_WAIT_MS`, 10 minutes) is raised to match. It
  must treat `SIGTERM` as "answered in the session": exit at once without output. The
  app learns it from the connection closing and resolves the card then (PRD 09 FR-5, AC-7), well
  before the next hook.
- **RPL-2:** the card does not need to say the session is "now asking in its own window" after a
  short hold: the session asks from the start. It shows the decision, with no countdown, until it
  is answered in either place.
- **PRD 09 FR-1, FR-2 and FR-4:** the hold is Q82's, not 20 seconds, and the card shows no
  remaining time. FR-2's worry about empty
  output is settled: it does not fail closed, though `{}` stays the output.
- **HKH-9 (Q54):** the 6-second reminder still fires during a hold, so a held prompt reads as still
  open, which is right: it is.
- **CNV-3:** the conversation can say which tool calls Nakama allowed or denied, from
  `permissionDecision.source: "hook"`.
