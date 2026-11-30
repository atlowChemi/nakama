# HKH-P2: `agent_needs_input` versus Desktop's `wrap_up`

- **Date and versions:** 2026-11-30. macOS 26.4.1, Claude Desktop 7.37095.0 with its bundled
  Claude Code 2.1.331, and a terminal Claude Code for comparison. Same capture as
  [HKH-P1](HKH-P1-permission-events.md#setup), which describes it.
- **Issue:** [#22](https://github.com/atlowChemi/nakama/issues/22)
- **Question:** "In Desktop sessions that end turns with a question, log `Notification` hooks and
  `PreToolUse` for `mcp__ccd_turn__wrap_up`; compare timing and content." Done when "the write-up
  says whether `agent_needs_input` replaces the internal tool, and HKH-4's approach is fixed". Also
  asked with it: does any hook field or allowlisted variable carry the title Desktop generates for a
  new session?

## Setup

Part B ran in the Desktop session S1, after Part A:

- **B1:** "create a file, then ask me with buttons whether to keep it"; a button was clicked.
- **B2:** "ask me a question in plain text and stop"; left unanswered.
- **B3:** the session left idle for two minutes.

The terminal session S2 gives the comparison for idle notifications. Fixtures:
[`fixtures/hkh-p2/`](fixtures/hkh-p2/) (`desktop-wrap-up-question`, `desktop-plain-question`,
`cli-idle-prompt`). Session titles in them are placeholders ("Generated title"), except Desktop's
fixed placeholder "New session".

## Observations

### A question with buttons (B1)

Times in ms from the prompt:

| ms     | Hook               | Detail                                                                                             |
| ------ | ------------------ | -------------------------------------------------------------------------------------------------- |
| 0      | `UserPromptSubmit` |                                                                                                    |
| 2,795  | `PreToolUse`       | `mcp__ccd_turn__update_plan`, `items: [{content, status}]`, `scope`                                |
| 2,801  | `PostToolUse`      | same, response text "Plan shown (2 steps)."                                                        |
| 3,334  | `PreToolUse`       | `Write`, then `PermissionRequest` at 3,347, allowed, `PostToolUse` at 6,987                        |
| 9,631  | `PreToolUse`       | `mcp__ccd_turn__wrap_up`, `tool_input: { actions: [{label}, {label}], ask, blocked: true, recap }` |
| 9,638  | `PostToolUse`      | same `tool_input`, `tool_response: [{type: "text", text}]`                                         |
| 11,029 | `Stop`             | no `Notification` before or after                                                                  |
| 14,480 | `UserPromptSubmit` | the click: `prompt` is exactly the clicked button's `label`                                        |
| 16,600 | `Stop`             |                                                                                                    |

- `wrap_up` comes 1.4 s before `Stop`; its `PostToolUse` 7 ms after `PreToolUse` (`duration_ms`
  2 to 6 in all four calls). Both carry the full `tool_input`. MCP tool hooks also carry
  `mcp_server: { name: "ccd_turn", source: "sdk" }`.
- **Every completed Part A turn in Desktop also called `wrap_up`**, with `recap` only (three
  calls; the denied and interrupted turns did not). Desktop's
  response text tells the two apart: with a question it says the question is shown in the next-step
  box; without one, that "nothing is pending" and no box is drawn. `blocked: true` appeared only
  with the question.
- A clicked button arrives as an ordinary `UserPromptSubmit` whose prompt is the label. Nothing
  else marks it as an answer.
- Only `update_plan`'s `items` form was recorded (not `advance`, `done` or `start`).

### A plain-text question, and idling (B2, B3)

The plain-text question ended with `Stop` only: the turn called no tool, so there was no `wrap_up`,
and no `Notification` followed. The session then sat idle for 74 s, and after the next turn for
about three minutes (B3), and fired nothing.

**Desktop sessions never fired `Notification` except for `permission_prompt`.** Over the whole
capture, no Desktop probe session sent `idle_prompt` or any other type, across idle gaps of 74 to
186 s. The terminal sent `idle_prompt` ("Claude is waiting for your input", no `prompt_id`) 60.2 s
after a `Stop` and 60.0 s after a `/clear`, but not after an interrupt (HKH-P1).

**`agent_needs_input` never fired**: the seven `Notification` records in the capture are
`permission_prompt` (4), `idle_prompt` (2, terminal) and `auth_success` (1, terminal).

### Desktop's generated title

- **`CLAUDE_CODE_SESSION_NAME` was in none of the 160 records.** The helper records the name of
  every `CLAUDE*` variable, so it was not set: not for new sessions, not for sessions resumed after
  Desktop restarted, not after `/clear`. The helper's `host_title` (PRD 04 FR-5b) was empty
  throughout. (Sessions started by another session's `start_session`, which pass a title, were not
  part of the capture.)
- **The title arrives in the payload field `session_title`.** In Desktop it is on
  `UserPromptSubmit` from the session's **second** prompt on, and on `SessionStart` with
  `source: "resume"`. It is never on `Stop`, tool hooks, `Notification` or `SessionEnd`, and never
  in the terminal sessions (none was renamed).

| Session                                 | First prompt | Later prompts                  | `SessionStart` (resume) |
| --------------------------------------- | ------------ | ------------------------------ | ----------------------- |
| S1, new                                 | no title     | the generated title (11 of 11) | —                       |
| S3, new, first turn stopped             | no title     | `"New session"`                | `"New session"`         |
| S6, S1's Desktop session after `/clear` | no title     | not observed                   | the generated title     |

So Desktop generates the title during or after the first turn and hands it to Claude Code with the
next prompt. When its first turn is interrupted, it hands over its placeholder, "New session". After
`/clear`, the new Claude Code session had no title on its first prompt, although the Desktop session
kept its title; its later prompts were not observed (it next appeared resumed, with the title).

- **Nakama already reads it.** The helper maps `session_title` to `title` on `session.started` and
  `turn.started`, and the reducer ranks that title first. So Nakama shows Desktop's title from the
  second prompt on, and the first prompt's preview until then; a session with one prompt never gets
  it. A session like S3 would show "New session".
- **Transcripts were not read** (not approved). A transcript-based approach would need: the owner's
  approval to read `transcript_path`; a probe sampling Desktop transcripts to learn whether
  Desktop's generated title is written there at all, in which line type and how soon after the first
  turn (Claude Code's title lines are undocumented; spec "Not yet tested: Transcripts"); and the
  backend, not the helper, reading only those lines, for example by scanning the file's tail after a
  session's first `Stop` until a title appears, holding nothing else from it. It would close the
  first-turn gap only if Desktop writes the title to the transcript before the second prompt, which
  is unknown.

## Answer

**No.** `agent_needs_input` never fired in Desktop, nor did any `Notification` for a question or an
idle session; `permission_prompt` is the only type Desktop sessions sent. It does not replace
`wrap_up`. HKH-4 keeps the internal tool: `PreToolUse` for `mcp__ccd_turn__wrap_up` with a
non-empty `ask` carries the question and the button labels (`actions[].label`) 1.4 s before the
turn's `Stop`, and that `Stop` maps to Needs you (question). The answer is the next
`UserPromptSubmit`, whose prompt equals the clicked label. A plain-text question is
indistinguishable from any finished turn and stays Idle.

**Title:** no environment value carries Desktop's title; `session_title` in `UserPromptSubmit` (from
the second prompt) and in `SessionStart` (`resume`) does, and Nakama already uses it. The gap is the
first turn, and "New session" after an interrupted first turn.

## Consequences

- **HKH-4** (plan updated): `wrap_up` stays; no `agent_needs_input` path. Map a `wrap_up` with `ask`
  to the question, ignore one with `recap` only, and drop a pending question when the turn ends
  without `Stop` (Desktop's Stop button after `wrap_up`, HKH-P1 A5). Treat Desktop's "New session"
  as no title. The fixtures here are its golden inputs.
- **Spec question Q44** (new): titles come from `session_title`, not `CLAUDE_CODE_SESSION_NAME`;
  the spec, PRD 04 FR-5b and FR-7 ("Claude Code never sends the title it generates") need
  correcting, and the first-turn gap needs a decision.
- The spec's fallback "fall back to `agent_needs_input`" for Desktop's `ccd_turn` tools (Risks
  table) does not exist; if the tools change, Desktop questions show as Idle.
