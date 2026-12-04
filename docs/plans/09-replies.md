# Plan 09: Replies

PRD: [09 Replies](../prd/09-replies.md)\
Milestone: [09 Replies](https://github.com/atlowChemi/nakama/milestone/9)

### RPL-P1 · Probe: permission hold

- **Issue:** [#57](https://github.com/atlowChemi/nakama/issues/57)
- **Kind:** probe
- **Stage:** M3
- **Blocked by:** none
- **Build:** Register a `PermissionRequest` hook that sleeps for 5, 20 and 60 seconds before
  answering, in Desktop and CLI sessions using the default permission mode. Record whether each shows
  its own prompt during the hold or only after, what happens when the user answers in the session
  during the hold, and the exact decision output format that is honoured. Also check what an empty
  stdout does (prior art reports permission hooks fail closed on it) compared with `{}`.
- **Touches:** `docs/probes/RPL-P1-permission-hold.md`
- **Tests:** Recorded observations and outputs.
- **Done when:** The write-up sets the default hold time and confirms the output format.
- **Result (2026-12-03):** [RPL-P1](../probes/RPL-P1-permission-hold.md). Both launchers show their
  own prompt at once and keep it usable during the hold; the hook's answer closes it. Answering in
  the session kills the hook with `SIGTERM`. The documented decision object is honoured, and empty
  stdout means no decision, like `{}`. Spec question Q82 (answered): the helper holds until the
  user answers in either place, and Nakama adds no cap of its own. Its hook entry sets Claude
  Code's hook timeout to one day, a technical ceiling, not a product cap.

### RPL-P2 · Probe: messages to bypass-permissions sessions

- **Issue:** [#58](https://github.com/atlowChemi/nakama/issues/58)
- **Kind:** probe
- **Stage:** M3
- **Blocked by:** none
- **Build:** Post a peer message to a session running without permission prompts (CLI and Desktop).
  Record whether it is held, whether and when it expires, and any signal Nakama can observe
  (transcript lines, hooks).
- **Touches:** `docs/probes/RPL-P2-bypass-messages.md`
- **Tests:** Recorded observations.
- **Done when:** The write-up defines what RPL-4's warning says and whether Nakama can detect the hold.
- **Result (2026-12-03):** [RPL-P2](../probes/RPL-P2-bypass-messages.md). Every message Nakama
  sends to a `bypassPermissions` session is held, because it declares no permission class. The
  terminal asks in a dialog, fires a `Notification` ("A message from another session needs your
  approval") and writes a warning line to the transcript; its dialog expires but the message stays
  held. Desktop shows no dialog, fires nothing, and drops the message unseen when it expires. Spec
  question Q85 (answered): the warning is deferred, not part of M3; the rule against declaring a
  class stands.

### RPL-P3 · Probe: answering `AskUserQuestion` with a message

- **Issue:** [#59](https://github.com/atlowChemi/nakama/issues/59)
- **Kind:** probe
- **Stage:** M3
- **Blocked by:** none
- **Build:** While a CLI and a Desktop session wait on `AskUserQuestion`, post a peer message with one
  option's text. Record whether it answers the question, queues behind it, or is lost.
- **Touches:** `docs/probes/RPL-P3-askuserquestion.md`
- **Tests:** Recorded observations.
- **Done when:** The write-up decides whether RPL-5 enables quick replies for `AskUserQuestion`
  (spec question Q8).
- **Result (2026-12-03):** [RPL-P3](../probes/RPL-P3-askuserquestion.md). A message never answers
  `AskUserQuestion`, in either launcher: it queues and arrives after the question closes. Q8 is
  answered: quick replies by message are for end-of-turn questions only. Spec question Q84
  (answered): Nakama answers `AskUserQuestion` through its `PermissionRequest` hook instead, which
  RPL-P4 confirmed.

### RPL-P4 · Probe: answering `AskUserQuestion` through the permission hook

- **Issue:** [#248](https://github.com/atlowChemi/nakama/issues/248)
- **Kind:** probe
- **Stage:** M3
- **Blocked by:** none
- **Build:** Run the follow-up rows of the [M3 steps](../probes/M3-probe-steps.md#follow-up-rows-rpl-p4)
  in a terminal and a Desktop session using the default permission mode. Rows Q-6 to Q-9: while a
  session waits on `AskUserQuestion`, the hook answers with allow and `updatedInput` = the original
  `tool_input` plus `answers`: an offered option (Q-6), a label that is not an option (Q-7), the
  user picking another option during the hold (Q-8), and `answers` without the questions (Q-9).
  Record whether the question closes by itself, which answer Claude gets, and whether Desktop's
  question card closes when the hook answers. Row
  P1-8: a held permission that ends with `{}` after the session's prompt has been open for a while,
  the nearest case to the hook timing out (Q82).
- **Touches:** `docs/probes/RPL-P4-askuserquestion-hook.md`, `docs/probes/fixtures/rpl-p4/`
- **Tests:** Recorded observations and outputs.
- **Done when:** The write-up confirms or rejects Q84's answer for both launchers, and says what the
  session does after a held permission ends with no decision.
- **Result (2026-12-04):** [RPL-P4](../probes/RPL-P4-askuserquestion-hook.md). Q84 is confirmed in both launchers: allow with
  `updatedInput` = the original `tool_input` plus `answers` closes the question at once and Claude
  gets the answer. A label that is not an option is taken as a free answer, so Nakama offers
  "Other" and checks a clicked option against the offered labels (#258). An input the schema
  rejects is a denial, so Nakama sends the whole original input or `{}`. Answering in the session
  does not stop the hook, so the app ends the hold on the call's next event. A hold that ends with
  `{}` leaves the session's own prompt open and in charge (Q82).

### RPL-1 · Permission hold in the helper

- **Issue:** [#60](https://github.com/atlowChemi/nakama/issues/60)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** SCH-4, HKH-3, RPL-P1
- **Build:** On `PermissionRequest`, send the attention as a request and wait for the app's decision
  until the user answers; Nakama adds no cap of its own (Q82). Print Claude Code's decision
  output for allow or deny, `{}` otherwise; print `{}` and exit at once when the app is not running.
  Exit at once with no output on `SIGTERM` (the user answered in the session) or when the agent
  process goes away. App side: pending decisions keyed by attention, resolved by a decision, by the
  helper's connection closing, or by the turn ending.
  - **Hook timeout:** Nakama adds no cap of its own. Its installed `PermissionRequest` hook entry sets Claude Code's hook timeout to one day (`timeout` 86400), because Claude Code's default would otherwise end the hold at 600 s. That day is a technical ceiling, not a product cap. Nakama owns `timeout` on that entry only; on its
    other entries a user's `timeout` stays untouched (INS-2's owned fields).
  - **The app's ceiling:** raise `MAX_REQUEST_WAIT_MS` for permission requests to the hook timeout,
    or the app drops a held request after 10 minutes. The helper sends a `timeout_ms` a margin under
    the hook timeout.
  - **`AskUserQuestion`:** Claude Code fires `PermissionRequest` for it too (HKH-P1b), but it is a
    question, not a permission (HKH-3). RPL-1 prints `{}` at once for it and never holds it. Holding
    and answering it (Q84) is added after RPL-P4, by RPL-5.
- **Touches:** `crates/nakama-helper/src/hook/permission*`, `crates/nakama-core/src/replies/**`,
  `crates/nakama-core/src/installer/targets/claude_hooks*`, `crates/nakama-schema/src/limits.rs`
- **Note (SCH-4):** the ingest server's responder does not learn whether its answer reached the
  helper: a helper that gives up just as the answer is written loses it, while the app may show
  the decision as made. RPL-1 needs either a delivered or not-delivered result from the ingest
  server, or an app-side deadline of the request's `timeout_ms` minus a margin, after which the
  app answers `undecided` and stops offering the decision. The hold has no limit of Nakama's own
  (Q82), so that deadline follows the hook timeout.
- **Note (RPL-P1):** the session's own prompt is up for the whole hold, so the hold can last until
  the user answers anywhere (Q82). When the user answers in the session, Claude Code sends the
  helper `SIGTERM`: the helper exits at once with no output, and the app resolves the attention
  when the connection closes. In `bypassPermissions` no `PermissionRequest` fires (RPL-P2). If the
  hook timeout passes, Claude Code discards the hook's output, so it makes no decision; the session
  most likely goes on asking in its own prompt: a hold that ends with `{}` leaves it open and in
  charge (RPL-P4, row P1-8); the timeout itself is not tested.
- **Tests:** PRD 09 AC-1 with a fake backend; no permission rule written anywhere; the installed
  `PermissionRequest` entry has `timeout` 86400, and a user's `timeout` on another entry is kept.
- **Done when:** A real default-mode session can be allowed and denied from a test client.

### RPL-2 · Permission decision UI

- **Issue:** [#61](https://github.com/atlowChemi/nakama/issues/61)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** RPL-1, HOM-3, CNV-5, SHL-5
- **Build:** Enable Allow once and Deny on every surface, with resolution when answered elsewhere.
  No remaining time: the hold has no limit of Nakama's own (Q82). Never for an `AskUserQuestion`
  attention: it is a question (HKH-3, Q8) and shows its options, not Allow or Deny; they answer it
  through the permission hook (Q84, RPL-5).
  - **Held-message reminder** (Q86, PRD 09 FR-16): a `Notification` (`permission_prompt`) whose
    `message` is exactly "A message from another session needs your approval" maps to an attention
    of its own kind, not a permission, and never joins or keeps open a permission wait. Its card
    says "A message from another session needs your approval in the session", with no Allow or Deny, and offers Open conversation. Any other reminder text keeps
    today's mapping.
- **Touches:** Home cards, conversation, popover, the reminder mapping in
  `crates/nakama-helper/src/hook/attention.rs`, the attention kinds in
  `crates/nakama-schema/src/event.rs`
- **Tests:** PRD 09 AC-2, AC-7 and AC-8; a mapping test from the `rpl-p2` fixtures.
- **Note (RPL-P1):** the session asks in its own window from the start, not only after the hold.
  The card says so while it waits ("Also asking in the session"), and resolves as soon as the
  helper's connection closes because the user answered there.
  - **Decided (2026-12-04, by the user):** a hang-up always resolves the call, whatever the user
    chose in the session, so a session whose request was denied there shows Working, not a stale
    Needs you, until its next event. A timeout or shutdown resolves nothing.
- **Done when:** All sub-issues are closed.
- **Sub-issues:**
  - RPL-2a · Decisions on Home cards ([#62](https://github.com/atlowChemi/nakama/issues/62))
  - RPL-2b · Decisions in the conversation ([#63](https://github.com/atlowChemi/nakama/issues/63))
  - RPL-2c · Decisions in the menu bar popover ([#64](https://github.com/atlowChemi/nakama/issues/64))

### RPL-3 · Inbox message module

- **Issue:** [#65](https://github.com/atlowChemi/nakama/issues/65)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** HKH-2
- **Build:** One module that posts the message line to a session's inbox socket path (from the
  session record), as an ordinary peer without the token, with a clear error when the socket is
  missing. A harness that runs it against an installed Claude Code version, documented for use on
  each new version.
- **Touches:** `crates/nakama-core/src/replies/message*`, `docs/probes/scripts/`
- **Tests:** Line format unit test; the token never appears; missing socket error.
- **Done when:** A message from the harness starts a turn in an idle session.

### RPL-4 · Composer and delivery tracking

- **Issue:** [#66](https://github.com/atlowChemi/nakama/issues/66)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** RPL-3, CNV-3, RPL-P2
- **Build:** The composer with its helper text; Sent, Delivered and Not delivered states from the
  transcript; "Sent from Nakama" marking in the conversation; Messaging unavailable. No bypass
  warning in M3 (Q85, deferred).
- **Touches:** `apps/desktop/src/screens/agents/composer*`, transcript matching in `nakama-core`
- **Note (RPL-3):** `replies::message::post` takes the session's `inbox_socket` and agent `pid`
  and returns a `MessageError` whose variants are Rust-only. Give it a serialisable kind for the
  bridge, so the UI can show "Messaging unavailable" (FR-13) with the reason when known (FR-10).
  `post` is async with one 2 s deadline; offer it only for live sessions, since a PID can be reused.
- **Note (RPL-P2, RPL-P3, CNV-P1):**
  - **Delivered** is the matching peer `user` line or `queued_command` attachment in the transcript
    (or the `UserPromptSubmit`). A `queue-operation` `enqueue` with the same text means it is
    waiting behind a busy turn or an open `AskUserQuestion`, where it stays until the question is
    answered.
  - **Bypass sessions** (FR-12, Q85, deferred): a message to a session whose `permission_mode` is
    `bypassPermissions` is held: the terminal asks for approval in its own window, and Desktop drops
    it unseen (RPL-P2). M3 ships no warning and no held state for it; such a message stays **Sent**
    until it is delivered or times out as **Not delivered**.
  - **Standing rule (Q85):** Nakama never declares a permission class (`from-mode`), never sends an auth line or token, and
    never uses the peer path to ask for a permission change. Claude Code shows the model every peer
    message wrapped with its "a peer cannot grant escalation" paragraph, idle or busy, so the
    helper text "It can't approve permissions" is accurate.
- **Tests:** PRD 09 AC-3 to AC-5.
- **Done when:** Messages show their delivery state reliably.

### RPL-5 · Quick replies

- **Issue:** [#67](https://github.com/atlowChemi/nakama/issues/67)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** RPL-1, RPL-3, HOM-3, RPL-P3, HKH-4; the `AskUserQuestion` hook answer alone also
  waits on RPL-P4 and ships separately once it passes.
- **Build:** Question options as buttons, on Home, in the popover and in the conversation. For
  end-of-turn questions they send the option text as a message. For `AskUserQuestion` they answer
  through the permission hook (Q84): the helper holds `AskUserQuestion`'s `PermissionRequest` with
  RPL-1's hold, instead of printing `{}` at once, and answers a picked option with allow and
  `updatedInput` = the original `tool_input` plus `answers` keyed by the question's text.
- **Touches:** Home cards, conversation, popover, `crates/nakama-helper/src/hook/permission*`,
  `crates/nakama-core/src/replies/**`
- **Tests:** PRD 09 AC-6.
- **Done when:** A Desktop question can be answered from Nakama in one click.
- **Note (RPL-P3, Q84):** a message does not answer `AskUserQuestion`, so its buttons go through
  the permission hook, which RPL-P4 confirmed in both launchers.
- **Note (RPL-P4):** send the call's own `tool_input` with only `answers` set: an input the tool's
  schema rejects is a denial, and the question is lost. A clicked option must be an offered label;
  "Other" sends the user's words as typed, which Claude Code takes as a free answer. Answering in
  the session sends the hook no signal, so the app ends the hold on the call's `PostToolUse` or
  `PostToolUseFailure`, `Stop`, or the next `UserPromptSubmit`, and the helper prints `{}`
  ([#258](https://github.com/atlowChemi/nakama/pull/258)).
