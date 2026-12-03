# RPL-P2: messages to bypass-permissions sessions

- **Date and versions:** 2026-12-03. macOS 26.4.1. Terminal Claude Code 2.1.332. Claude Desktop
  with its bundled Claude Code 2.1.334 (Agent SDK 0.3.334). Nakama `main` at `e5db9e5`, with the
  [M3 probe kit](M3-probe-steps.md).
- **Issue:** [#58](https://github.com/atlowChemi/nakama/issues/58)
- **Question:** when Nakama posts a message to a session that bypasses permission prompts, is it
  held? Does the hold expire, and when? What can Nakama observe about it (hooks, transcript lines)?

## Setup

The owner ran rows B-D1 to B-D3 and B-1 to B-6 of the [M3 probe steps](M3-probe-steps.md).
`m3 send` posted the documented message line to the session's inbox socket as an ordinary peer: no
token, no auth line, no reply address, as Nakama will (PRD 09 FR-9). It read the socket for 3 s
after writing.

| Label | Launcher | Mode                | Rows         |
| ----- | -------- | ------------------- | ------------ |
| D2    | Desktop  | `bypassPermissions` | B-D1 to B-D3 |
| T3    | terminal | `bypassPermissions` | B-1 to B-6   |

The terminal session's config set `dialogExpiry` to `60s` (the documented default is 5 minutes).
Desktop sessions read the real user settings, so D2 had the default.

**Fixtures.** [`fixtures/rpl-p2/`](fixtures/rpl-p2/). Besides hook runs they hold the probe's
`probe: "inbox-sent"` lines (what was sent, to which mode, and any reply).

## Observations

**Terminal (T3).** Every message was held, and the session showed a dialog: "Held message from
another session", from "an unidentified session [verified pid N]". It said the sender did not attest
its permission mode and this session bypasses permission prompts, showed the message, and offered:
Deny (drop it and tell the sender), deliver it to Claude, and always deliver (which sets
`crossSessionInbound` to `accept`).

| Row  | What the owner did                       | Hooks                                                        | Result                                            |
| ---- | ---------------------------------------- | ------------------------------------------------------------ | ------------------------------------------------- |
| B-2  | Delivered it from the dialog             | `Notification` 6.1 s after the send; then `UserPromptSubmit` | Claude replied as asked                           |
| B-4  | Left the dialog alone                    | `Notification` 6.1 s after the send                          | Dialog closed after 60 s; the message stayed held |
| B-3  | Denied it in the dialog                  | `Notification` 6.1 s after the send                          | Not delivered                                     |
| B-5b | Delivered it during a foreground command | `Notification` 6.1 s after the send, while the command ran   | Delivered in the same turn, after the command     |
| B-6  | Ran `touch` with a hold armed            | `PreToolUse`, `PostToolUse` only                             | No `PermissionRequest` in `bypassPermissions`     |

- **The reminder.** Each held message fired `Notification` with `notification_type:
  "permission_prompt"` and `message: "A message from another session needs your approval"`. No
  `PermissionRequest` came with it. A tool permission's reminder says "Claude needs your permission"
  (terminal) or "… to use <tool>" (Desktop), so the `message` text tells them apart.
- **The transcript.** Each held message wrote a `system` line, `subtype: "informational"`,
  `level: "warning"`: "Held peer message — from an unidentified session [verified pid N]; preview:
  «…» — not delivered to Claude (1 held). The sender did not attest its permission mode and this
  session bypasses prompts. Review it below, or set "crossSessionInbound" to "accept"." Delivering
  it wrote another: "Released 1 held cross-session message to Claude's queue (you approved it)."
  Denying or the dialog's expiry wrote nothing.
- **Expiry closes the dialog, not the hold.** B-4's dialog closed after 60 s and the message was
  still listed as held ("1 held"), neither delivered nor dropped.
- **Delivery.** A delivered message became an ordinary peer turn: `UserPromptSubmit` with the raw
  text, as in [CNV-P1](CNV-P1-transcripts.md#messages-from-other-sessions) C-5, or mid-turn after the
  running command (B-5b), as in C-6b.
- **The sender heard nothing.** `m3 send` read nothing back in any row. Claude Code has hold
  receipts ("Your message is held for the recipient user's approval…", "declined", "expired"), but
  it sends them only to a sender's reply address, and a plain peer has none.

**Desktop (D2).** The message was held with no dialog; Desktop cannot show one (documented). The
session showed "message not yet delivered", and by the owner's check 15 minutes later "not
delivered — approval timed out · Message from another session. Claude has not seen it: the sender
did not state its permission mode." No hook about the message fired for D2 after the send (only
`SessionEnd`, when the session was archived), and its transcript has no
line about the message at all: no `queue-operation`, no `informational` line. The probe did not
time the expiry; the documented default is 5 minutes.

**What "attest" means.** A session's own messages to a peer carry the sender's permission class.
In C-7 ([CNV-P1](CNV-P1-transcripts.md#messages-from-other-sessions)) a terminal session's
`SendMessage` arrived wrapped as `<cross-session-message … from-mode="prompting">`, and the
receiver's transcript has `origin.fromMode: "prompting"`. Claude Code 2.1.332 describes `fromMode`
as "the sending session's permission class as declared by the host that injects this message",
`bypass` or `prompting`. A session that bypasses prompts holds a peer message for one of two
reasons, in Claude Code's own words:

- `no-mode-asserted`: the sender declared no class. This is every message Nakama sends.
- `mode-mismatch`: the sender declared a different class. A peer Claude session in the default
  mode is held too.

Only a sender that declares `bypass` gets through without approval. `crossSessionInbound: "accept"`
in the receiving session turns the hold off; `"hold"` holds every peer message.

## Answer

- **Held:** yes, in both launchers, every message Nakama sends to a session in
  `bypassPermissions`, because Nakama declares no permission class.
- **Expiry:** the terminal's dialog closes after `dialogExpiry`, but the message stays held until
  someone delivers or denies it in the session. Desktop drops it unseen when `dialogExpiry` passes.
- **What Nakama can observe:**
  - **Terminal:** a `Notification` with `message` "A message from another session needs your
    approval" 6.1 s after the send, and the transcript's `informational` warning line naming the
    held message by its preview. Delivery shows as the usual `UserPromptSubmit`.
  - **Desktop:** nothing. Only the target's `permission_mode` (`bypassPermissions` in every hook
    payload) and the absence of a `UserPromptSubmit` say what happened.
- **Permission holds:** none to make. `PermissionRequest` does not fire in `bypassPermissions`
  (B-6).

## Consequences

- **RPL-4 (PRD 09 FR-10, FR-12):** spec question
  [Q85](../spec-questions.md#q85--messages-to-sessions-that-skip-permission-prompts) is answered
  (2026-12-03): the warning is deferred, not part of M3, since this is a niche case. Kept here for
  when it is taken up: before sending to a session whose last `permission_mode` is
  `bypassPermissions`, the composer would warn:
  - **Terminal:** "This session skips permission prompts, so it holds messages from other sessions
    until you approve them in its own window."
  - **Desktop:** "This session skips permission prompts. Claude Desktop holds messages from other
    sessions and can't ask you about them, so this message will likely expire unseen. Type in the
    session instead."
  - After sending, a terminal message shows **Held for approval in the session** once the reminder
    or the `informational` line arrives, and **Delivered** if it is released. A Desktop message
    shows **Not delivered** with "held by the session" after the timeout, since nothing else will
    come.
- **No faked attestation:** Nakama must never declare a permission class to get past the hold: no
  `from-mode`, no auth line, no token. It has no permission mode of its own, and declaring `bypass`
  would deliver unreviewed text to a session that runs tools without asking. Q85 keeps this as a
  standing rule, warning or not.
- **HKH-3 and Q54:** a `permission_prompt` reminder can come with no `PermissionRequest`. Spec
  question Q86 (answered 2026-12-03): the attention mapping reads the `message`, and "A message
  from another session needs your approval" counts as a held message, not a tool permission, so it
  does not open or keep a permission wait for a call. Nakama shows it with no Allow or Deny
  (RPL-2). Either way it is a real "needs you": the session
  waits for the user's approval.
- **RPL-1:** nothing to hold in `bypassPermissions`.
