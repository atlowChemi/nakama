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

### RPL-1 · Permission hold in the helper

- **Issue:** [#60](https://github.com/atlowChemi/nakama/issues/60)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** SCH-4, HKH-3, RPL-P1
- **Build:** On `PermissionRequest`, send the attention as a request and wait for the app's decision
  up to the hold time; print Claude Code's decision output for allow or deny, `{}` otherwise; print
  `{}` and exit at once when the app is not running. App side: pending decisions keyed by attention, with expiry.
  Not for `AskUserQuestion`: Claude Code fires `PermissionRequest` for it too (HKH-P1b), but it is
  a question, not a permission (HKH-3). The helper prints `{}` at once and never holds it, since
  allowing it from Nakama would answer nothing.
- **Touches:** `crates/nakama-helper/src/hook/permission*`, `crates/nakama-core/src/replies/**`
- **Note (SCH-4):** the ingest server's responder does not learn whether its answer reached the
  helper: a helper that gives up just as the answer is written loses it, while the app may show
  the decision as made. RPL-1 needs either a delivered or not-delivered result from the ingest
  server, or an app-side deadline of the request's `timeout_ms` minus a margin, after which the
  app answers `undecided` and stops offering the decision. How long the hold is, and where it is
  set, is spec question Q82.
- **Tests:** PRD 09 AC-1 with a fake backend; no permission rule written anywhere.
- **Done when:** A real default-mode session can be allowed and denied from a test client.

### RPL-2 · Permission decision UI

- **Issue:** [#61](https://github.com/atlowChemi/nakama/issues/61)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** RPL-1, HOM-3, CNV-5, SHL-5
- **Build:** Enable Allow once and Deny on every surface, with the remaining hold time, the "now asking
  in its own window" state after the hold, and resolution when answered elsewhere. Never for an
  `AskUserQuestion` attention: it is a question (HKH-3, Q8) and shows its options, not Allow or
  Deny.
- **Touches:** Home cards, conversation, popover
- **Tests:** PRD 09 AC-2 and AC-7.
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
  transcript; "Sent from Nakama" marking in the conversation; Messaging unavailable; the bypass warning
  per RPL-P2.
- **Touches:** `apps/desktop/src/screens/agents/composer*`, transcript matching in `nakama-core`
- **Note (RPL-3):** `replies::message::post` takes the session's `inbox_socket` and agent `pid`
  and returns a `MessageError` whose variants are Rust-only. Give it a serialisable kind for the
  bridge, so the UI can show "Messaging unavailable" (FR-13) with the reason when known (FR-10).
  `post` is async with one 2 s deadline; offer it only for live sessions, since a PID can be reused.
- **Tests:** PRD 09 AC-3 to AC-5.
- **Done when:** Messages show their delivery state reliably.

### RPL-5 · Quick replies

- **Issue:** [#67](https://github.com/atlowChemi/nakama/issues/67)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** RPL-3, HOM-3, RPL-P3, HKH-4
- **Build:** Question options as buttons that send the option text, on Home, in the popover and in the
  conversation; for `AskUserQuestion`, enabled or replaced with "answer in the session" per RPL-P3.
- **Touches:** Home cards, conversation, popover
- **Tests:** PRD 09 AC-6.
- **Done when:** A Desktop question can be answered from Nakama in one click.
