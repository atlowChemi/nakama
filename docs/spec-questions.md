# Spec questions

Places where the spec (or the design) looks wrong, contradictory or underspecified. The spec's
decisions are not changed in the PRDs; each question has a proposal, and names the tasks that need an
answer before they start. Answered questions move to the end with their answer.

Priority: **Before M1** questions block the first milestone. **Before task** questions block only the
tasks listed.

## Before M1

All answered.

## Before task

### Q1 · Cost needs stored token counts

- **Spec:** "Transcripts read in place, on demand … never stored", read "while a conversation is
  open". The Usage screen shows 30 days of API-equivalent cost by model and project, and the details
  rail shows session tokens and cost.
- **Issue:** Cost over 30 days needs token counts from every transcript, including sessions never
  opened, so the backend must read transcripts in the background and keep the counts.
- **Proposal:** Allow a background pass that extracts usage counts only (per session, model and day)
  into a `usage_ledger` table; no message content is ever stored. Update the spec's Storage table.
- **Blocks:** USG-5.

### Q4 · One permission, two hooks

- **Spec:** `PermissionRequest` and `Notification` (`permission_prompt`) both map to
  `attention.requested` (permission).
- **Issue:** If both fire for one prompt, the session gets two attentions and, without care, two
  notifications.
- **Proposal:** Deduplicate by session and tool call and treat the second as an update.
  `PermissionRequest` carries no `tool_use_id`; prior art ([Orca](prior-art.md)) matches it to the
  open `PreToolUse` with the same agent id, agent type, tool name and input, and caps open calls at 32
  because interrupted calls never resolve. Adopt that rule; HKH-P1 confirms the fields.
- **HKH-P1 (2026-11-30):** Both hooks fire, in Desktop and the terminal.
  [HKH-P1](probes/HKH-P1-permission-events.md) found:
  - `PermissionRequest` follows `PreToolUse` within 6 to 221 ms on every prompt (2 to 192 ms in
    HKH-P1b). It has no
    `tool_use_id` and, in a main-agent call, no agent fields. It shares `session_id`, `prompt_id`
    and `tool_name` with its `PreToolUse`, and has a byte-identical `tool_input` (12 of 12).
  - `Notification` (`permission_prompt`) fires exactly 6 s later, and only if the prompt is still
    open. It carries `session_id` and `prompt_id`, and nothing about the tool.
  - Updated proposal: the helper sends a digest of the raw `tool_input` bytes on `tool.started` and
    on the permission attention.
  - The backend keys the attention by the `tool_use_id` of the newest open call with the same
    `prompt_id`, tool name and digest. With no match, the key is the session and `prompt_id`;
    `prompt_id` was missing on one retried turn.
  - The match works from both sides, in either arrival order, like the host links in
    `store/links.rs`. `PreToolUse` is async and `PermissionRequest` is waited for (Q34), so the
    attention can arrive before its `tool.started`. A later `tool.started` with the same session,
    `prompt_id`, tool name and digest re-keys the open attention to its `tool_use_id`.
  - The notification only updates an open attention with the same `prompt_id`. It opens one only
    when none is open.
- **HKH-P1b (2026-11-30):** [HKH-P1b](probes/HKH-P1b-second-capture.md) found:
  - `AskUserQuestion` fires a `PermissionRequest` for the same call, with the same `tool_input`.
    It joins the question attention its `PreToolUse` opened, as an update, and never adds a
    permission.
  - A sub-agent's `PreToolUse` and `PermissionRequest` both carry `agent_id` and `agent_type`, as
    prior art said. `agent_id` joins the match key; a main-agent call has none.
- **HKH-3 (2026-12-01):** built as proposed. The match also requires the call not to have
  finished before the request; with no such call, the first matching call that started after it
  is its call, since the async `PreToolUse` can be stamped after the waited-for
  `PermissionRequest` (seen in 3 of 150 runs under load). Both hooks are stamped when the helper
  starts, before stdin. With no match, the wait is keyed by prompt, agent, tool and
  digest rather than by prompt alone, so two lost `PreToolUse` in one prompt stay two waits (an
  agent asks one at a time, so the newer replaces the older anyway).
- **Blocks:** HKH-3.

### Q5 · Events while Nakama is not running

- **Spec:** The helper exits when Nakama is not running; sessions are created from the first event
  that arrives.
- **Issue:** Events sent while Nakama is closed are lost. A session that started waiting on a
  permission while Nakama was closed stays invisible (or shows its old status) until its next event,
  which may not come until the user acts in the session.
- **Proposal:** Show sessions with unknown recent state as "status unknown since <time>", and add a
  bounded spool: when the socket is missing, the helper appends lifecycle events (not tool events) to
  a per-session file in `~/.nakama/spool/` (0700 directory, 0600 files, capped at 5 MB, emptied after 7
  days), which the app replays on start. Prior art ships exactly this, which makes it lower risk than
  it looked; it still never blocks the hook.
- **Blocks:** ING-5 (startup reconciliation).

### Q7 · How attention resolves

- **Spec:** `attention.resolved` is an event kind; Needs you returns to Working "when answered or
  resumed".
- **Issue:** Claude Code has no hook for "the user answered the prompt in the terminal" or "the user
  interrupted with Esc". Interrupting a turn may not fire `Stop`, leaving a session Working or Needs you
  indefinitely.
- **Proposal:** Infer resolution from the next event for the session (`PostToolUse`, another
  `PreToolUse`, `Stop`, `UserPromptSubmit`) and, for permission holds, from the helper's own outcome.
  For interrupts, rely on the next `UserPromptSubmit`, and show "no activity for <time>" on sessions
  stuck mid-turn. Prior art adds three signals to use: `PostToolBatch` settles a permission wait Claude
  denied itself (no `Post*` hook fires), `PostCompact` ends a manual compaction that fired no `Stop`,
  and `Elicitation` and `ElicitationResult` open and close MCP dialogs. HKH-P1 records what an
  interrupt fires and confirms these.
- **What ING-1 does meanwhile** (the reducer in `nakama-core`; HKH-P1 should check both against
  real sessions):
  1. **An attention is scoped to its tool call.** A permission on call `a` is closed only by a newer
     event of call `a` (`tool.started`, `tool.finished`, `attention.resolved`), a new prompt, a turn
     end or a session event. Calls `b`, `c`, … starting and finishing do not close it, because
     parallel calls fire their `PreToolUse` hooks together. An attention with no `tool_use_id` is
     closed by any newer tool event. The cost: when the user denies a permission and no `Post*` hook
     fires, the session stays Needs you while the agent goes on, until `PostToolBatch` (mapped to
     `attention.resolved`), the next prompt or `Stop`.
  2. **One attention at a time.** A newer `attention.requested` replaces the older one. With
     permission `a`, then permission `b`, then `tool.finished(b)`, the session reads Working while
     `a` may still be pending. Keeping a set of open attentions would fix it if HKH-P1 shows two
     prompts can be open at once.
- **HKH-P1 (2026-11-30):** In both Desktop and the terminal, these fire **no hook at all**:
  denying a permission, Esc at a permission prompt, Esc while a prompt is sending, Desktop's Stop
  button (even after `wrap_up`), and a Ctrl+C that interrupts a turn. There is no `Post*`, no
  `Stop`, and in the terminal no `idle_prompt` within 75 s. The next `UserPromptSubmit` is the only
  later signal, so the proposal's fallback stands: rely on the next prompt, and show "no activity
  for <time>".
  - Allow shows up as the call's `Post*` hook.
  - ING-1's rule 1 matches what was seen. Rule 2 was never tested: no two prompts were open at once,
    and parallel calls were not run.
  - `PostToolBatch`, `PostCompact` and `Elicitation` were not installed in the capture, so they are
    still unconfirmed.
- **HKH-P1b (2026-11-30):** [HKH-P1b](probes/HKH-P1b-second-capture.md) found, in both launchers:
  - **Rule 2 holds within one agent's batch.** Several calls in one message ask for permission one
    at a time: the next call's `PreToolUse` fires only after the previous call's `Post*`. Two of
    its permission prompts were never open at once. Untested: a main agent and a background
    sub-agent, or two sub-agents, each with a prompt open at once. A background sub-agent asks
    after the turn's `Stop` (Q48), so this is plausible.
  - **Denying a call ends the batch.** No hook fires for the calls after it, not even
    `PostToolBatch` or `Stop`.
  - **`PostToolBatch` settles only a call a rule refused.** For such a call it is the only hook,
    and its `tool_response` is the denial. But that call never opened an attention, so
    `PostToolBatch` adds nothing to resolving one.
  - **Dismissing `AskUserQuestion` with Esc fires nothing**, like Esc at a permission prompt.
  - **Compaction ends no turn.** A manual `/compact` opens no turn (no `UserPromptSubmit`, no
    `Stop`), and an auto-compaction mid-turn lets the turn go on. So `PostCompact` must not be
    mapped to a turn end.
  - **`ElicitationResult` closes an MCP form**, whatever its `action`.
- **Affects:** PRD 04's table of additional hooks. Its `PostToolBatch` row (`attention.resolved`)
  and `PostCompact` row (`turn.finished`) no longer hold. HKH-3 maps neither, and HKH-6 keeps
  compaction out of turn state.
- **M3 probes (2026-12-03):**
  - **A held permission resolves when the helper is stopped.** When the user answers a prompt in
    the session while the `PermissionRequest` hook still waits, Claude Code sends the hook
    `SIGTERM` within about 2 s ([RPL-P1](probes/RPL-P1-permission-hold.md)). For a held request,
    the helper's connection closing is the "answered in the session" signal, well before any
    later event.
  - **`AskUserQuestion` dismissed:** the terminal's Esc fires no hook (as HKH-P1b), but Desktop's
    Skipped fires `PostToolUse` with the answer `"[No preference]"`
    ([RPL-P3](probes/RPL-P3-askuserquestion.md)). A message queued behind the question arrives as a
    `UserPromptSubmit` in the same turn, which closes the question by rule 1.
  - **A `UserPromptSubmit` can come mid-turn:** a message that arrives while a tool runs is
    delivered after the tool's `PostToolUse`, before the turn's only `Stop`
    ([CNV-P1](probes/CNV-P1-transcripts.md)). It closes open waits as a new prompt does, but does not
    start a new turn.
- **Blocks:** RPL-2.

### Q10 · MCP server identity, tokens and its config entry

- **Spec:** "Each session's MCP connection gets a per-session token."
- **Design:** The `~/.claude.json` entry runs the app's helper directly, with no guard.
- **Issues:**
  1. A stdio MCP server does not obviously know which session launched it, and nothing says who
     issues the token or how the server receives it.
  2. With no guard, deleting the app makes Claude Code report a failing MCP server in every session.
     Not a broken session, but noisy, and against "a deleted app never breaks a session" in spirit.
  3. `nakama push` has no session: its panels need an owner and a way to be removed.
- **Proposal:** (1) The server identifies its session by its parent PID (matched to the PID from hook
  events) and receives a token from the app on first contact; MCP-P1 checks this. (2) Point the entry
  at the guard script with an `mcp` argument, which runs a minimal empty MCP server when the app is
  gone. (3) Script owners named by a `--owner` flag, with the same retention.
- **Blocks:** MCP-2, MCP-3.

### Q11 · Aggregator output tools

- **Spec:** The aggregator writes "through the same MCP tools agents use, every item marked
  inferred".
- **Issue:** The six tools cover panels and `workstream_report`; there is no tool for notes, phase
  proposals or links to other sessions, and no way to mark items inferred.
- **Proposal:** Aggregator-only tools (`note_upsert`, `phase_propose`, `session_link_propose`),
  callable only with the aggregator's identity, that always write source Inferred.
- **Blocks:** AGG-2.

### Q12 · The aggregator sees itself

- **Spec:** The aggregator is a headless Claude Code run, triggered after `turn.finished`. A
  `SessionStart` hook adds one line of context to every session.
- **Issues:**
  1. The aggregator's own run fires Nakama's hooks: it appears as a session and its `turn.finished`
     triggers the next run.
  2. The `SessionStart` line costs tokens in every session, including the aggregator's.
- **Proposal:** Launch the aggregator with an environment marker the helper forwards, so its session
  is labelled, hidden and excluded from triggers; skip the `SessionStart` line for it. Keep the line
  to one short sentence.
- **Blocks:** AGG-3, SUM-3.

### Q13 · Updates and network egress

- **Spec:** "No network egress except GitHub and Linear APIs" and "Signed, notarized .dmg with the
  Tauri updater".
- **Issue:** The updater checks a remote manifest, which is egress the rule forbids.
- **Proposal:** Allow update checks to the release host (GitHub Releases, so still GitHub), make them
  a setting that is on by default, and list them in the privacy page.
- **Blocks:** PKG-3.

### Q14 · Claude limits for Desktop-only users

- **Spec:** Claude limits come from the status line forwarder.
- **Issue:** The status line runs in the CLI's terminal UI. If Desktop's Code tab does not run it,
  someone using only Desktop gets no Claude limits.
- **Proposal:** USG-P1 checks. If Desktop does not run it, the Usage screen says "limits update while
  a terminal Claude Code session is open". Prior art also reads limits from Claude's OAuth usage
  endpoint (`api.anthropic.com/api/oauth/usage`) with the user's Claude credentials, which works
  without the status line. It is undocumented, reads credentials, and adds network egress the spec
  forbids, so it is listed only as an option for the maintainer to accept or reject.
- **Blocks:** USG-2, USG-4.

### Q15 · Codex cost

- **Spec:** Codex is read for `rate_limits` only.
- **Design:** Codex appears in the cost chart and the by-model table.
- **Issue:** Codex cost needs token counts from the same `token_count` events, and a price for each
  Codex model.
- **Proposal:** Read Codex token usage from `token_count` events too, counts only, as in Q1.
- **Blocks:** USG-5.

### Q16 · Color meaning in the design

- **Spec:** "Color carries meaning only: amber = needs you, blue = working, gray = idle."
- **Design:** Stats uses amber and blue as decoration (personal-best icons, review bars, the heatmap,
  "up" deltas). The installer diff uses blue for added lines and amber for removed ones. The logo has
  one amber node.
- **Proposal:** Keep the logo (it signals "one of your crew needs you"). For Stats and the diff, use a
  neutral accent palette that does not reuse the status hues, or confirm that the rule only applies
  to session status.
- **Blocks:** STA-3, INS-3 (colors only; both can start with the design as is).

### Q17 · Copy: "your nakama", and "dashboard"

- **Spec and design:** The screen is "Agents"; some design copy says "dashboard" ("Sent from the
  dashboard", "the dashboard's MCP tools"). The footer of connected sources differs between boards
  ("Codex · logs" versus "Linear · GitHub").
- **Proposal:** Use "Nakama" wherever the design says "dashboard". Use "your nakama" for the crew of
  agents where it reads naturally (the Agents list heading, empty states such as "None of your nakama
  need you"), keeping the sidebar label "Agents" for clarity. List every connected source in the
  footer.
- **Blocks:** None (copy can change in any task).

### Q18 · "Allow" or "Allow once"

- **Spec:** "Allow or Deny for permissions". **Design:** "Allow once".
- **Proposal:** "Allow once", since allowing never writes a rule and the label says so.
- **Blocks:** None.

### Q19 · Who "you" are, and what a streak is

- **Spec:** Stats counts your commits and reviews, with streaks.
- **Issues:** Which commits are yours (git author emails across work and personal identities, and
  commits an agent made as you)? The design counts streaks in workdays; the spec does not say.
- **Proposal:** You are the `gh` login plus all git author emails in your git configs, editable in
  Settings. Streaks count consecutive workdays (Monday to Friday) with at least one commit; weekend
  commits count toward totals but neither extend nor break a streak.
- **Blocks:** SYN-1, STA-1.

### Q21 · Is ⌘K global?

- **Spec:** "Search (⌘K) finds sessions and projects from anywhere."
- **Issue:** "Anywhere" could mean anywhere in the app or a system-wide hotkey. A global ⌘K would
  clash with many apps.
- **Proposal:** ⌘K inside the window; optionally a configurable global hotkey later.
- **Blocks:** SHL-6.

### Q22 · Next step and Linear phases

- **Spec:** Each workstream "ends with the next step"; Linear provides "any phases in their
  description".
- **Issues:** Where the next step comes from (rules or the aggregator) is not stated, nor the format
  of phases in a Linear description.
- **Proposal:** Next step from rules (PRD 14 FR-11), replaced by the aggregator's suggestion when
  present, marked inferred. Phases are a Markdown task list or numbered list under a "Phases" heading
  in the description; anything else is left to the aggregator.
- **Blocks:** SUM-4, SYN-3.

### Q23 · OpenCode conversation source

- **Spec:** OpenCode has "Conversation: Yes"; transcripts are read in place.
- **Issue:** OpenCode has no Claude-style transcript file; its conversations live in its own storage
  and behind its server API (which disappears when the instance exits).
- **Proposal:** OPC-P1 decides; prefer the on-disk storage (works after the instance exits), read on
  demand.
- **Blocks:** OPC-3.

### Q24 · Ignore list matching

- **Spec:** An ignore list for tool-internal agents, "for example a launcher's own background agent in
  its support folder".
- **Proposal:** Match by working directory prefix and by launcher; ship with no defaults, and offer
  "Ignore sessions like this" on a session.
- **Blocks:** ING-7.

### Q25 · Docs site domain and analytics

- **Not in the spec** (the docs site was added later).
- **Proposal:** No analytics at all, matching the app's privacy principle; a `workers.dev` address
  until the name probe ends, then a custom domain.
- **Blocks:** DOC-1.

### Q27 · Dock icon

- **Spec:** "Nakama starts at login, has no Dock icon."
- **Design (Icon board):** The icon appears in the Dock only while the window is open.
- **Proposal:** Follow the design: no Dock icon while only the menu bar item is running; show it while
  the window is open so ⌘Tab and Mission Control work.
- **Probe (SHL-P1):** Both options work in Tauri 2.12, with no Dock icon at launch either way
  (`LSUIElement` plus the accessory policy set before the app runs). Showing the icon switches the
  activation policy when the window opens and closes; see `docs/probes/SHL-P1-menu-bar.md`.
- **Built (SHL-3, 2026-12-01):** the proposal, pending an answer. `src-tauri/src/window.rs` holds
  the rule in one place, so the other option means changing one step there.
- **Blocks:** SHL-3.

### Q41 · ⌘Q while Nakama should keep running

- **Spec:** Nakama keeps running when its window is closed; the menu bar menu has Quit (PRD 06,
  FR-1).
- **Issue:** ⌘Q is not specified. In SHL-P1, ⌘Q, the Dock's Quit and logout all end in the same
  AppKit call, which Tauri 2.12 cannot intercept: the app quits. Only the app menu's Quit item can
  be replaced, to make ⌘Q close the window instead; the Dock's Quit and logout quit either way.
- **Options:**
  1. ⌘Q quits Nakama, as in any Mac app (what Tauri does by default).
  2. ⌘Q closes the window and Nakama keeps running; only the menu bar menu's Quit quits.
- **Proposal:** Option 1. It is the macOS convention, and Nakama starts again at the next login.
- **Built (SHL-3, 2026-12-01):** option 1, pending an answer: the default app menu's Quit stays.
  Every quit path ends in `RunEvent::Exit`, which flushes state.
- **Blocks:** SHL-3.

### Q42 · The window when Nakama starts at login

- **Spec:** "Nakama starts at login." A login launch and a manual launch are not told apart.
- **Issue:** Opening the window at every login is intrusive, but a manual launch from Finder or
  Spotlight that shows nothing looks broken. A login launch through `SMAppService` may be
  recognisable from the launch Apple event. In SHL-P1 the event differed between a manual launch
  (`prdt` empty) and a launch from a notification click (`prdt ilpb`), but a login launch was not
  run; SHL-3 records it.
- **Proposal:** A login launch shows only the menu bar item. A manual launch, or launching Nakama
  again while it runs, opens the window. If a login launch cannot be recognised, the window opens
  on launch only until onboarding is done.
- **Built (SHL-3, 2026-12-01):** the proposal, pending an answer. The window is created hidden; at
  launch, an `oapp` Apple event with `prdt` `lgit` keeps it hidden, and any other launch opens it.
  Debug builds append each launch's event to `$TMPDIR/nakama-launch.log`, for the logout and login
  check in the SHL-3 pull request. If that check shows a login launch carries no `lgit`, the
  fallback (open until onboarding is done) waits for onboarding (M5).
- **Blocks:** SHL-3.

### Q43 · When to ask for notification permission

- **Spec:** A native notification fires when a session enters Needs you (PRD 06, FR-6); denied
  permission shows in Settings (FR-8).
- **Issue:** macOS asks once, in a system dialog, when the app requests permission. Asked at a bad
  moment, the answer is often no and hard to change later. Nothing is shown before permission is
  granted. In SHL-P1's ad hoc build the dialog never appeared: the request failed with
  "Notifications are not allowed for this application" until notifications were turned on in System
  Settings by hand. A Developer ID build may behave differently (PKG-P1), but Nakama cannot rely on
  the dialog either way.
- **Options:**
  1. At the end of onboarding, next to start at login, with a sentence on why. Request permission;
     if `getNotificationSettings` then reports denied or not determined, show why and a button that
     opens System Settings › Notifications.
  2. The first time a session needs you (that first notification is lost), with the same fallback.
  3. No request; onboarding only explains and links to System Settings › Notifications.
- **Proposal:** Option 1. The request costs nothing when the dialog does not appear, and the
  fallback covers that case; Settings shows the same fallback while notifications are off (FR-8).
- **Until onboarding (M5):** SHL-4 does not ask on its own. Settings › Notifications shows the
  status, with a Turn on notifications button that requests permission while it is not
  determined, and an Open System Settings button when it is off or the request did not turn it
  on. Notifications stay off until the user presses one of them. Onboarding takes over the request
  when it is built.
- **Blocks:** onboarding (M5); SHL-4 built the interim above.

### Q44 · Desktop's title comes in `session_title`, not the environment

- **Spec:** Desktop sets `CLAUDE_CODE_SESSION_NAME` (its title, generated or edited) in every Claude
  Code process it starts, and the helper sends it as the host title (PRD 04 FR-5b). PRD 04 FR-7
  adds that `session_title` is the custom title only ("Claude Code never sends the title it
  generates").
- **Issue:** [HKH-P2](probes/HKH-P2-agent-needs-input.md) found the opposite with Desktop 7.37095.0:
  - `CLAUDE_CODE_SESSION_NAME` was in none of the 160 records: not in new sessions, not in resumed
    ones, not after `/clear`.
  - Desktop's generated title arrives as `session_title` on `UserPromptSubmit` from the second
    prompt on, and on `SessionStart` (`resume`). HKH-P1b found it on Desktop's `SessionStart`
    (`compact`) too. It never arrives on `Stop`.
  - The helper already forwards `session_title`, so the title appears from the second prompt on. A
    one-prompt session never gets it.
  - After `/clear`, the new process had no title on its first prompt; its later prompts were not
    observed (it next appeared resumed, with the title).
  - When the first turn is interrupted, Desktop sends its placeholder, "New session", which Nakama
    would show as the title.
- **Options:**
  1. Accept the gap. Correct the spec and PRD 04 (FR-5b, FR-7). Treat "New session" from
     `claude-desktop` as no title. Keep reading the variable in case Desktop sets it for sessions
     started with a title.
  2. Option 1, and also read the title from the session's transcript after its first `Stop`, once
     a transcript probe shows that Desktop writes it there in time. This needs the owner's approval
     to read transcripts, and the backend reads only that line.
- **Proposal:** Option 1 now; revisit option 2 with the conversation view (plan 08), which reads
  transcripts anyway.
- **HKH-4 (2026-12-01):** the "New session" part of option 1 is built: from Desktop's own Claude
  Code, `session_title` "New session" reads as no title. The spec and PRD 04 FR-5b and FR-7 are
  not corrected yet.
- **Affects:** HKH-4, the spec's Claude Code section and decision "Hook data only", PRD 04.

### Q46 · Desktop's `/clear` starts its successor with `startup`

- **Spec:** A session counts as its host session's own only when it reported the host session id
  first, or Desktop started it there under a new session id (`SessionStart` source `clear` or
  `resume`). Any other session reporting the id is nested, and its host title is ignored.
- **Issue:** In [ING-P1](probes/ING-P1-desktop-liveness.md), Desktop's `/clear` ended the
  process (`SessionEnd` `other`). The next prompt started a new process with source `startup`, a new
  session id and the same `CLAUDE_CODE_HOST_SESSION_ID`. Under the rule, the successor counts as
  nested: its Desktop title is ignored, and it is not linked to the session that started the
  Desktop session. It only regains both after a relaunch resumes it (`resume`). The terminal's
  `/clear` does send `clear`, from the same process.
- **Proposal:** Also count a `startup` session as the host session's own when every session already
  counted as the host session's own had Ended before it started. This promotes no nested session
  that is already running (the store's rule against promotion still holds). A process started from
  a session's shell runs while that session runs, so it stays nested. The remaining risk is a
  background `claude -p` from that shell that starts after the session ended, which is rare.
- **Affects:** the store's host links (`store/links.rs`, ING-2), HKH-4.

### Q47 · Desktop declines MCP forms by itself

- **Spec:** `Elicitation` and `ElicitationResult` open and close a question attention (PRD 04's
  additional hooks), and a question needs you.
- **Issue:** In [HKH-P1b](probes/HKH-P1b-second-capture.md), Claude Desktop showed no MCP form.
  - Each `Elicitation` was followed 21 to 26 ms later by `ElicitationResult` with
    `action: "decline"`, so the tool got a decline it never asked the user about.
  - The terminal showed the form and waited for the answer. No `Notification` fires while a form
    is open, in either launcher.
  - Mapped as is, every Desktop elicitation is a Needs-you that lasts 20 ms. It could still raise
    a notification, or a badge flash, for a question nobody can answer.
- **Options:**
  1. Open the attention on `Elicitation` in every launcher, and hold notifications and the badge
     for a short grace (about 1 s). An attention resolved within the grace never notifies. This
     applies to every attention, so it also covers other instant resolutions.
  2. Ignore `Elicitation` from `claude-desktop` entirely.
  3. Both.
- **Proposal:** Option 1. It needs no knowledge of Desktop, and keeps working if Desktop starts
  showing forms.
- **HKH-3 (2026-12-01):** takes option 2 for now: the helper sends nothing for
  `Elicitation` and `ElicitationResult` when `CLAUDE_CODE_ENTRYPOINT` is `claude-desktop`, so a
  Desktop form is never a Needs-you. Option 1's grace still matters for other instant
  resolutions and stays with SHL-4. If Desktop starts showing forms, the helper's check is the
  one line to remove.
- **Affects:** HKH-3, the notifications task (SHL-4).

### Q48 · Background work after a turn ends

- **Spec:** A turn runs from `UserPromptSubmit` to `Stop`. Needs you comes from attentions during
  it, and Home previews the latest prompt.
- **Issue:** In [HKH-P1b](probes/HKH-P1b-second-capture.md), the model ran a sub-agent in the
  background, in both launchers.
  - The turn's `Stop` came first, listing the sub-agent in `background_tasks`.
  - The sub-agent's permission prompt came after that `Stop`.
  - When the sub-agent finished, Claude Code started a turn of its own. Its `UserPromptSubmit`
    prompt was a `<task-notification>…</task-notification>` block written by Claude Code, not by
    the user.
  - In the terminal, a prompt the owner typed during that turn shared its `prompt_id`, and its tool
    calls ran under a new `prompt_id` with no `UserPromptSubmit` of their own.
- **Proposal:**
  1. An attention opens whatever the turn state, so a permission after `Stop` shows Needs you. An
     attention with an `agent_id` closes only on its own call's events, or on that sub-agent's
     `SubagentStop`. A main-agent turn end or a new prompt does not close it: under Q7's rule 1 it
     would close while the sub-agent still waits.
  2. The session shows running background work, from `Stop`'s `background_tasks` and from
     `SubagentStart` and `SubagentStop`, keyed by `agent_id`. It clears on the matching
     `SubagentStop`, or on a `Stop` that no longer lists the task.
  3. A prompt that begins with `<task-notification>` starts a turn but is never used as the
     prompt preview, or as the title fallback.
  4. A tool event under a `prompt_id` the backend has not seen sets Working, as any tool event
     does.
- **HKH-3 (2026-12-01):** proposal 1 is built: a wait carries its `agent_id`, and a sub-agent's
  wait closes only on its own call's events, that sub-agent's other tool events when its call is
  unknown, its `SubagentStop`, another of its calls starting (it asks one at a time), or a
  session start or end; and the next main prompt when it was asked inside a main turn with no
  turn end since (a foreground sub-agent, whose Esc fires no hook). A session can wait on the
  main agent and a sub-agent at once. Rule 4 holds: a sub-agent's tool events after the main `Stop` read as
  Working until the next turn ends.
- **HKH-4 (2026-12-01):** proposal 3 is built for questions: `turn.started` carries
  `task_notification` for a prompt that begins with `<task-notification>`, which then has no
  preview; such a turn, and its calls, leave a question that ended the previous turn open.
- **HKH-6 (2026-12-02):** proposal 2 is built for sub-agents: `turn.finished` carries `Stop`'s
  background sub-agents, and the session's running sub-agents come from `SubagentStart`,
  `SubagentStop` and the newest such list, which ends one that started before it and is not on it.
  Background shells are not tracked. Home does not show the running sub-agents yet.
- **Affects:** HKH-3, HKH-6, ING-1 (prompt previews, and closing attentions).

### Q50 · Are an ignored session's events stored?

- **Spec:** "An ignore list (by working directory prefix or launcher) hides matching sessions from
  every view and from notifications" (PRD 03, FR-18); the spec keeps it "for tool-internal agents".
- **Issue:** Nothing says whether Nakama still stores what an ignored session reports. Storing it
  keeps a session's history if the entry is later removed; not storing it keeps nothing of
  sessions the user chose not to watch, such as another app's own agents, with their prompts and
  folders.
- **Options:**
  1. Store everything and only hide it.
  2. Drop an ignored session's events as they arrive; hide what is already stored.
  3. Option 2, and also delete the stored events of sessions an added entry matches.
- **Proposal:** Option 2, the more private default without deleting anything on an edit. Matching
  at arrival uses the folder as reported and the launcher, without reading the disk, so a session
  matched only through its repository or a symlink is stored and hidden. What was stored before
  an entry was added stays hidden until retention removes it. Retention ends it when the entry is
  added, with a soft synthetic `session.ended` (reason `ignored`), so a session shown again later
  is not frozen in its old status. Implemented in ING-7
  ([ignore list](ignore-list.md)).
- **Affects:** ING-7, INS-7b.

### Q87 · Hit areas of links inside text

- **Spec:** Q31's answer: "every control gets a hit area of at least 44 px" (PRD 06 FR-15).
- **Issue:** Links inside an agent's message (CNV-3, ADR 0003) sit in running text, one line tall.
  Giving each a 44 px hit area would spread the lines apart, or let neighbouring links and lines
  overlap, which Q31 also forbids. WCAG 2.2's target-size criterion (2.5.8) exempts targets in a
  sentence or block of text for this reason.
- **Proposal:** Exempt links inside rendered markdown text (`.md-link`) from the 44 px rule, as
  WCAG 2.5.8 does; every other control keeps it. CNV-3's markdown stories exempt them with this
  question until it is answered.
- **Blocks:** nothing (CNV-3 ships with the exemption).

### Q88 · Delivery states, the timeout, and what Nakama remembers sending

- **Spec:** "a sent message is **Sent**; it becomes **Delivered** when it appears in the
  transcript … A message not seen within a timeout shows **Not delivered** with the reason when
  known" (PRD 09 FR-10). The conversation shows "messages sent from Nakama marked with their
  delivery state" (spec, Agents: the conversation).
- **Issue:** FR-10 names no timeout, and the transcript shows a fourth state: a message that
  arrives while the session is busy, or waits on `AskUserQuestion`, is queued (`queue-operation`
  `enqueue`) until the session takes it, which can be long after any timeout (RPL-P3, CNV-P1).
  "Sent from Nakama" also needs a record of what Nakama sent; the spec does not say where it lives,
  and storing message text would go against keeping no transcript content (PRD 08 FR-3).
- **Proposal:** as RPL-4 builds it.
  - Four states: **Sent**, **Waiting** (the session's queue holds the text: "the session takes it
    when it's free"), **Delivered**, and **Not delivered**.
  - **Not delivered** after 5 minutes with neither, Claude Code's documented `dialogExpiry`
    default, after which Claude Desktop drops a message it held for approval (RPL-P2). A session
    that takes or queues a message shows it at once, so only a held or lost message gets that far.
    Waiting never times out, and a message seen later still turns Delivered.
  - While the transcript cannot be read, the state says delivery cannot be checked.
  - Nakama keeps the messages it sent (session, text, time) in memory only, the last 256, and never
    in the database. After a restart, a message Nakama sent earlier shows as one from another
    session. A later inbox prompt with the same text in the same session shows as Nakama's too.
  - Messages not yet delivered show above the composer with their state, and the composer follows
    them again when the conversation is reopened, for an hour. A delivered message is the
    conversation's own item, marked "Sent from Nakama", with no separate "Delivered" label: being
    in the transcript is what Delivered means.
- **Blocks:** nothing (RPL-4 ships with the proposal).

### Q89 · A resume whose `session.started` never arrived

- **Spec:** "Ended has no way out except a newer `session.started` (a resumed session)" (PRD 03
  FR-8); a process exit is a hard end that a resume revives (FR-14).
- **Issue:** Claude Desktop resumes a session on a new process, with the same session id, after a
  relaunch or a crash (ING-P1). When that process's `SessionStart` never reaches Nakama (Nakama
  was not running, or the hook was lost), every later event of the new process is stored, its PID
  and plan included, but the session stays Ended for good, "PID … · exited", and liveness never
  watches the new process. Seen on a long-running Desktop session listed as Ended for two days
  while it kept working.
- **Options:**
  1. Keep the rule: such a session stays Ended until its next `SessionStart` (the next resume or
     compaction).
  2. An end ends its own process only: a newer event (other than an end) from another process
     than the one the end ended revives the session. Ends name their process by the event's
     `pid`: a hook's end carries its process's, and liveness's exit end now carries the exited
     one's. Events of the ended process itself still change nothing.
- **Proposal:** option 2. Liveness then watches the new process, so a revival by a process that
  is in fact gone is ended again at once. Exit ends stored before they named their process count
  any process's newer event, so a database holding such a session revives it when it is rebuilt
  (`STATE_FORMAT` 12). Only a process liveness could watch counts, on both sides: a Claude Code
  agent or background job with a PID above 1. Other agents report their hook's shell, new on
  every hook, and the helper reports launchd (PID 1) when the agent exited first, so their PIDs
  name no process, and their ends stay hard. A new process that got the dead process's PID back
  is told apart by its start time, which the store records with the session's launch. The
  revived session's launch is resolved for its new process, as on a `session.started`. The dead
  process's turn ends with it: until the new process starts a turn, a call or a wait, the
  revived session is Idle, whatever else it reports first.
- **Blocks:** nothing (shipped with the proposal).

### Q90 · Replying as the user in Claude Desktop

- **Spec:** messages "cannot … count as typed by you" (Replying to agents), and "Not in v1: any
  reply path that injects input into a terminal (AppleScript, accessibility APIs). Fragile and
  unsafe by design." Quick replies send the option text as a message (PRD 09 FR-14).
- **Issue:** agents refuse a message from another session as the answer to their question, so a
  quick reply sent as a message does not work: the agent asks again. RPL-P5 tried every socket
  route, the messaging token and a real child process included: each arrives as "Another Claude
  session sent a message". In Claude Desktop, macOS Accessibility does reach the session as the user
  ([RPL-P5](probes/RPL-P5-reply-as-user.md)). With the target session shown in the Code tab, setting
  the composer's text and pressing its Send button, or pressing a next-step button, lands with
  exactly the fields of the user's own input, without moving Desktop forward or taking keyboard
  focus. Buttons work behind another app, hidden and minimized. Text needs `AXValue` behind another
  app and `AXSelectedText` while hidden; while minimized, it lands only after restoring the window
  through Accessibility, which shows it for about 4 s. Desktop's
  link (`claude://code/continue?session=local_<id>`) switches to any session but always brings
  Desktop forward. Desktop's accessibility tree stops updating while it is hidden or minimized, so
  the screen can only confirm, and the session's hooks must decide whether it is safe to act.
- **Options:**
  1. Keep "Not in v1": quick replies stay messages, honestly labelled, and agents refuse them as
     answers.
  2. An Accessibility reply route for Desktop sessions only, after the user grants Nakama
     Accessibility: quick replies and the composer act in the Code tab as the user. Terminal
     sessions keep messages.
  3. As 2, and probe typing into terminals (tmux, cmux, iTerm2, Terminal) for terminal sessions.
- **Proposal:** option 2, with these rules from RPL-P5:
  - Act only when the session's hooks say it is idle (last hook `Stop`, no open
    `PermissionRequest` or `AskUserQuestion`) **and** the screen shows the target session: its id
    in the shown web area's URL, one ProseMirror composer, no permission buttons, no Stop button.
    The screen caught a background task the hooks reported idle; question cards were caught by
    the hooks only. The helper must also recognize a question card on screen (its "Skip" and
    "Submit" buttons): a requirement, not something RPL-P5 tested.
  - Type only into an empty composer: `AXValue` would replace a draft of the user's, and
    `AXSelectedText` adds to it, so Send would submit the draft too.
  - Press the button, or type and press Send: `AXValue` with the window shown, `AXSelectedText`
    with the app hidden. No key events, no clipboard.
  - Confirm delivery by the session's `UserPromptSubmit` with the sent text, never by reading the
    screen back, and never clear text from the composer: report text that was typed but not sent,
    and leave it.
  - The owner decides: with Desktop minimized, restore its window through Accessibility to type
    (shown for about 4 s, focus unchanged, minimized again) or say "Open Claude Desktop to reply";
    for a session Desktop does not show, open it there first (visible) or offer only "Open
    in Desktop"; and whether the Accessibility grant is asked for at onboarding or on first use.
  - The composer's helper text (PRD 09 FR-11) says which way a reply goes: "Sends as you in Claude
    Desktop" or "Arrives as a message from another session".
- **Blocks:** quick replies that answer as the user (PRD 09 FR-14) and any change to FR-11's
  helper text. Option 3 needs a terminal probe first.

## V2 direction

Questions raised by the spec's [V2 direction](spec.md#v2-direction) section and the V2 boards on
the design canvas (Q60 to Q80). V2 is not v1 scope: none of these blocks a v1 task, and every proposal keeps v1
as it is specified. Where a question touches v1, it is only through the four "do now" notes in PRDs
06, 08, 13 and 14.

### Q60 · "Observe, never own" and starting sessions

- **Spec:** The principle "Observe, never own. Nakama never launches or wraps agents", and "Starting
  new sessions from Nakama" under Out of scope. **V2:** "Observe every session, own only the ones
  started in Nakama", with New session (⌘N) and owned sessions.
- **Issue:** V2 reverses a product principle and an out-of-scope line. Owning a process means
  Nakama's bugs and updates can now stop an agent's work, which the v1 principle rules out.
- **Options:**
  1. Keep the v1 principle; V2 adds no owned sessions (Open in… only).
  2. Adopt the V2 principle, with owned sessions held to their own rule: a Nakama crash or update
     never stops them (the supervisor, Q61).
- **Proposal:** v1 keeps the principle and the out-of-scope line unchanged, and nothing in v1
  assumes ownership. Whether V2 adopts option 2 is the maintainer's call when V2 is planned; if it
  does, the principle and Out of scope are rewritten then, in one change.
- **Affects:** None in v1.

### Q61 · A runtime for owned sessions, and the supervisor

- **Spec:** The architecture table rejects a Node sidecar ("ships V8") and a separate LaunchAgent
  daemon ("more moving parts with no benefit"). **V2:** Claude Code runs through the Claude Agent
  SDK, which needs a JavaScript or Python runtime, under a supervisor that outlives the app and
  survives updates, which is a daemon.
- **Issue:** Owned sessions as described need both things the architecture rejected.
- **Options:**
  1. Ship a runtime (Node or Python) with the SDK, started by the supervisor.
  2. Drive the `claude` CLI directly from Rust with its streaming JSON input and output, which is
     what the SDK wraps: no extra runtime, but Nakama follows the CLI's protocol itself.
  3. For the supervisor: a LaunchAgent, the macOS way to outlive the app and an update; or a
     detached child process, which survives closing the window but not every update path.
- **Proposal:** No change to v1's architecture. If V2 adopts owned sessions, decide it in an ADR
  before any code, weighing option 2 first since it adds no runtime and no new dependency, and
  amend the two rejected rows then.
- **Affects:** None in v1.

### Q62 · Slack messages and network egress

- **Spec:** "No network egress except GitHub and Linear APIs (and the aggregator's own Claude Code
  run)"; Q13 extends that to update checks on GitHub Releases. **V2:** an optional Slack message,
  drafted by Claude, when requesting a review.
- **Issue:** Sending to Slack is a new egress host, and drafting the message is a new model call.
- **Options:**
  1. Slack's Web API, an opt-in integration listed on the privacy page.
  2. No Slack API: Nakama drafts the text and opens Slack (a deep link) or copies it, and the user
     sends it, so Nakama itself never reaches Slack.
  3. No Slack in V2.
- **Proposal:** v1's egress rule stays as is. For V2, option 2 first, since it needs no token and
  no new host; option 1 only as an explicit opt-in, decided with Q74.
- **Affects:** None in v1.

### Q63 · Asking on quit when the quit cannot be intercepted

- **Spec:** Q41: ⌘Q, the Dock's Quit and logout all end in one AppKit call that Tauri cannot
  intercept; only the app menu's Quit item can be replaced. **V2:** "Quitting Nakama asks whether
  to stop owned sessions or leave them running."
- **Issue:** On the Dock's Quit and at logout there is no chance to ask.
- **Options:**
  1. Ask where the quit can be intercepted (the menu bar menu's Quit, a replaced app menu item);
     elsewhere, leave owned sessions running under the supervisor.
  2. Never ask; a setting chooses stop or leave running.
- **Proposal:** Q41's proposal stands for v1. For V2, option 1: leaving sessions running is the
  safe default, because the supervisor outlives the app and nothing is lost.
- **Affects:** None in v1.

### Q64 · "Allow for this session"

- **Spec:** "Allowing is always for this one call. Nakama never writes permission rules"; Q18 names
  the button "Allow once" for that reason. **Design:** the Owned session board offers Allow once,
  Allow for this session and Deny.
- **Issue:** "For this session" is a standing decision, which v1 never makes.
- **Options:**
  1. Owned sessions offer only Allow once and Deny, as v1.
  2. For owned sessions only, "for this session" is held in Nakama's memory for that session and
     never written to any settings file.
  3. It writes a session-scoped rule through Claude Code.
- **Proposal:** v1 keeps Allow once only, for every session. For V2, option 2, limited to owned
  sessions, and Q18's reasoning is restated then.
- **Affects:** None in v1.

### Q65 · The next step for a task without phases

- **Spec:** Q22 proposes the next step from rules over a workstream's phases (PRD 14 FR-11),
  replaced by the aggregator's suggestion when present. **V2:** tasks, often without a ticket, show
  "the latest meaningful event or next step".
- **Issue:** A task with no ticket has no phases, so the rule has nothing to work from.
- **Options:**
  1. Phases stay, as optional facts of a ticket link; with none, the row shows the latest
     meaningful event from its sessions (a wait, a merged pull request, a failing check).
  2. The aggregator always supplies the next step, marked Inferred.
- **Proposal:** Q22 stands for v1. For V2, option 1, with the aggregator's suggestion on top when
  it runs, as Q22 already allows.
- **Affects:** None in v1 (SUM-4 keeps Q22).

### Q66 · The Home V2 board has no Pull requests item and no review count

- **V2:** Pull requests is a sidebar screen, and Home shows waiting reviews as a separate count.
  **Design:** The Home V2 board's sidebar has no Pull requests item and its Home has no review
  count; the New session, Owned session and Pull requests boards do show the item.
- **Proposal:** The text wins; the Home V2 board gains the sidebar item and the review count when
  the V2 design is next revised.
- **Affects:** None in v1 (design only).

### Q67 · Removed pull requests: restore by hand, or only when something happens

- **V2:** A removed pull request "stays hidden until something new happens on it". **Design:** the
  Pull requests board has a "Show N removed" control that brings every removed one back.
- **Issue:** The text has no manual restore; the board has no automatic one.
- **Options:**
  1. Both: removed pull requests come back on new activity, and a "Show removed" list restores
     one by hand.
  2. Only automatic resurfacing, as the text says.
- **Proposal:** Option 1, restoring one pull request at a time rather than all at once. A restored
  pull request has no AI review, since removing it discarded the review.
- **Affects:** None in v1.

### Q68 · The Needs you preview: on hover, or on focus only

- **V2:** "Hovering or focusing the card opens a popover", and in the same bullet, "opens on
  keyboard focus too, never on hover alone".
- **Issue:** The two sentences disagree on whether hover alone opens it.
- **Options:**
  1. Hover (after a short delay) or keyboard focus opens it; it stays open while the pointer is
     over it and closes with Escape (WCAG 1.4.13).
  2. Only keyboard focus or an explicit control on the card opens it; hover never does.
- **Proposal:** Option 1, since the popover's actions are the point and a pointer user should not
  need a second click. v1 is unaffected, except that SHL-5's popover becomes a shared component
  (PRD 06 FR-5a) that does not assume it fills its own window.
- **Affects:** None in v1 beyond PRD 06 FR-5a.

### Q69 · Milestone and inferred workstreams as tasks

- **Spec:** A workstream is "a Linear ticket, a GitHub milestone, or an inferred project". **V2:**
  "A v1 workstream is then simply a task with one ticket."
- **Issue:** That covers ticket workstreams only; milestones and inferred projects have no ticket.
- **Options:**
  1. A milestone is one more link target (task to milestone); an inferred project is a task with
     no ticket whose grouping is Inferred.
  2. Milestones and inferred projects disappear in V2; their sessions regroup by the five steps.
- **Proposal:** Option 1, so SUM-1's container can hold every v1 tracker from the start: its link
  kinds include a milestone, and a task's grouping has a source like every other fact.
- **Affects:** SUM-1, SUM-2.

### Q70 · What "actively worked on" means for blocks relations

- **V2:** Tickets linked by blocks or blocked by group "only while both tickets are actively worked
  on".
- **Issue:** "Actively worked on" is not defined.
- **Options:**
  1. The tracker says so: both tickets are in a started state.
  2. Nakama sees it: each ticket has a live session or an open pull request, or had one in the last
     few days.
  3. Either.
- **Also open:** the parent that defines a task ("the top-most active parent") is often a ticket
  not assigned to the user, which v1's sync never fetches. v1 stores only the related ticket's id
  (PRD 13 FR-13); whether and how V2 fetches such tickets, and how far up a chain, belongs to this
  question.
- **Proposal:** Option 3, with "recent" meaning the last 7 days, matching event retention. v1 only
  stores the relation and the tickets' states (SYN-2, SYN-3), which any option needs. For parents,
  V2 fetches the chain of parents of tickets the user works on, on demand and cached, since they
  change rarely.
- **Affects:** None in v1 beyond storing relations.

### Q71 · Owned Claude Code sessions and Nakama's own hooks

- **V2:** Owned sessions count toward Needs you, Working and Usage "like any other session".
- **Issue:** If an owned session loads the user's settings (which it needs for their memory files,
  permissions and other hooks), Nakama's hooks fire in it too. Nakama would then hear about one
  session twice, from its own stream and from the hook helper, and could count it twice or show two
  rows.
- **Options:**
  1. One session per Claude Code session id, whichever path reports it; the stream and the hooks
     update the same row.
  2. Owned sessions start with an environment variable that the helper sees, so it drops or marks
     their hook events.
  3. Owned sessions do not load the user's settings.
- **Proposal:** Options 1 and 2 together: one row keyed by the session id, as v1 already keys
  sessions, and hook events from owned sessions marked so the reducer prefers the stream. Option 3
  would make an owned session behave differently from the same session started in a terminal
  (without the user's memory files, permissions and other hooks), so starting in Nakama would
  change what the agent does.
- **Affects:** None in v1 (sessions stay keyed by source and session id).

### Q72 · Who owns a session after "Resume in terminal"

- **V2:** Owned sessions "can be … resumed in a terminal (`claude --resume <id>`)".
- **Issue:** If Nakama's process for the session is still running, two processes would write one
  transcript; if it stops, it is unclear whether the session is still owned.
- **Options:**
  1. Resume in terminal stops Nakama's process first; the session becomes an observed one, and
     loses its Owned label.
  2. Both run, and Nakama keeps ownership.
- **Proposal:** Option 1. Starting it again from Nakama later makes it owned again under the same
  id.
- **Affects:** None in v1.

### Q73 · "Open in…" a terminal without AppleScript

- **Spec:** Not in v1: "any reply path that injects input into a terminal (AppleScript,
  accessibility APIs)". **V2:** "Open in… a new terminal tab, or the user's launcher."
- **Issue:** Opening a tab that runs a command in many terminals needs AppleScript, and therefore
  the Automation permission.
- **Options:**
  1. No AppleScript: a terminal's own command line or URL scheme where it has one, else a
     `.command` file opened with `open`, which starts a new window.
  2. AppleScript only to open a new tab with a command, never to type into an existing session.
  3. Copy the command for the user to paste.
- **Proposal:** v1 unchanged. For V2, option 1 with option 3 as the fallback, so AppleScript stays
  out entirely.
- **Affects:** None in v1.

### Q74 · Slack authentication and token storage

- **V2:** Slack messages need "a connected Slack integration".
- **Issue:** If Nakama uses Slack's API (Q62 option 1), how it signs in and where it keeps the
  credential are not said. With Q62's deep link (option 2) there is no credential at all.
- **Options:**
  1. A token the user creates in their own Slack app and pastes in Settings, kept in the Keychain
     under the same rules as the Linear key (PRD 13 FR-7).
  2. OAuth through an app Nakama registers, which needs a client secret that a local app cannot
     keep private.
- **Proposal:** Only if Q62 chooses the API: option 1, never option 2.
- **Affects:** None in v1.

### Q75 · Cost and model for drafted messages and AI reviews

- **V2:** Claude drafts the Slack message; the AI review runs one or more tools, each with a model
  the user picks, and "its cost lands on Usage".
- **Issue:** Which model drafts messages, and whether these runs have limits like the aggregator's,
  are not said.
- **Proposal:** Both run through the user's own agent CLIs, like the aggregator, so no API key is
  needed. Drafts use a small model by default, configurable; reviews use the models the user picks.
  Both show on Usage under their own label. Reviews need no daily cap since each is started by
  hand, but the New review form shows the models chosen before starting.
- **Affects:** None in v1.

### Q76 · Where AI-review worktrees live, and their cleanup

- **V2:** The review runs "in a temporary worktree at the pull request's exact head commit".
- **Issue:** Where the worktree goes, when it is removed, and what happens for a pull request added
  by URL from a repository with no local clone are not said.
- **Proposal:** A detached worktree of the user's clone under Nakama's support directory, removed
  when the review finishes (the findings are kept, the checkout is not) and pruned at launch. With
  no local clone, Nakama offers a shallow clone into the same place, removed with the review.
  Read-only is enforced by the session's permission mode and tool list, not only by the prompt.
- **Affects:** None in v1.

### Q77 · `gh` scopes, several accounts, and writing to GitHub

- **V2:** Review requests to teams, and "several GitHub accounts … each through its own gh login".
- **Issues:**
  1. Listing a user's teams and requesting a team review may need scopes (such as `read:org`) that
     a given `gh` login lacks.
  2. Which account serves which repository is not said, and `gh auth switch` changes the user's
     active account for every other tool.
  3. V2 writes to GitHub (review requests, and findings posted as comments), while PRD 14 lists
     "Editing tickets or PRs from Nakama" as out of scope and v1 only reads.
- **Proposal:** Check scopes when the integration is connected and say which are missing, rather
  than failing on the first request. For accounts, read each login's token without switching
  (`gh auth token --user`), use the first that can read a repository's owner, remember it, and let
  Settings change it. v1's sync (SYN-2) uses the active account, as now. v1 stays read-only; if V2
  adopts the two writes, they are limited to those actions, each confirmed by the user, and PRD
  14's out-of-scope line is narrowed then.
- **Affects:** None in v1.

### Q78 · Where templates are stored

- **V2:** New session has "template buttons for repeated prompts".
- **Issue:** Where they live, and whether they are per tool or per repository, is not said.
- **Options:**
  1. In Nakama's own store, edited in Settings.
  2. As the agents' own reusable prompts (for example Claude Code's custom commands), which would
     mean writing into another tool's config.
- **Proposal:** Option 1, global with an optional repository filter. It keeps Nakama out of other
  tools' config beyond what the installer rules allow.
- **Affects:** None in v1.

### Q79 · Order and milestones for V2

- **V2:** The section describes a calmer Home with tasks, a Pull requests screen and owned sessions,
  with no order between them.
- **Proposal:** No V2 milestones, stages, labels or issues until v1 ships and these questions are
  answered. v1 carries only the four "do now" notes in PRDs 06, 08, 13 and 14, inside their
  existing tasks. A suggested V2 order: tasks and the calmer Home first (they build on v1's data),
  then Pull requests, then owned sessions, which change a principle and the architecture.
- **Affects:** None in v1.

### Q80 · Renaming `workstream_report`, and aggregator tools for tasks

- **Spec:** PRD 12 ships `workstream_report`; Q11 proposes aggregator-only tools (`note_upsert`,
  `phase_propose`, `session_link_propose`). **V2:** "`workstream_report` (later `task_report`)",
  the aggregator proposes groupings, and the user merges, splits and renames tasks.
- **Issues:**
  1. Renaming the tool breaks agents whose instructions or memory files already name
     `workstream_report`.
  2. Grouping, merging, splitting and renaming tasks go beyond `session_link_propose`, and the
     aggregator must never undo a user's correction.
- **Options:**
  1. Keep `workstream_report` as the only name, with task meaning.
  2. Add `task_report` and keep accepting `workstream_report` as an alias for the same handler;
     the `SessionStart` reminder names only the new one.
  3. Rename outright.
- **Proposal:** v1 ships `workstream_report` as specified, and AGG-2 keeps Q11's tools. For V2,
  option 2, plus aggregator-only `task_group_propose`, `task_merge_propose`, `task_split_propose`
  and `task_rename_propose`, all writing source Inferred under Q11's rules, and refused for any
  task or link a user correction already decided.
- **Affects:** None in v1.

## Answered

### Q2 · Socket framing and the return channel

- **Spec:** Producers send batches over the Unix socket; permission decisions "return through the
  helper"; the MCP server "relays every call to the app". The helper must "exit 0 within a few hundred
  milliseconds".
- **Issue:** The framing is not specified, nor how the app answers on the same connection. The
  few-hundred-milliseconds rule contradicts the permission hold (default 20 seconds).
- **Proposal:** Newline-delimited JSON, one batch per line, producer to app. For requests (permission
  decisions, MCP calls) the app writes exactly one response line on the same connection. The
  time limit applies to every hook except `PermissionRequest`, whose limit is the hold time plus a
  small margin.
- **Answer (2026-11-27):** Newline-delimited JSON, one batch per line; for requests the app writes exactly one response line on the same connection. The helper's time limit applies to every hook except `PermissionRequest`, whose limit is the hold time plus a margin.

### Q3 · Ordering key for events

- **Spec:** "Events older than the last applied one are ignored."
- **Issue:** Each hook runs in its own helper process, so events from one session can arrive out of
  order, and some (`PreToolUse` and `PermissionRequest`, or `PostToolUse` and `Stop`) fire within the
  same millisecond. Comparing wall-clock timestamps can drop a real event or apply a stale one.
- **Proposal:** Timestamps with microsecond precision from the helper, ties broken by a per-hook
  precedence (for example `tool.finished` before `turn.finished`), and "older" judged per kind of
  state (a late `tool.finished` must not undo a later `turn.finished`, but a late `attention.requested`
  for the same tool call must still apply). The reducer tests in ING-1 encode the rule.
- **Answer (2026-11-27):** Microsecond timestamps, ties broken by hook precedence, and "older" judged per kind of state.

### Q6 · Where Nakama's files live

- **Spec:** The socket is in "Nakama's support directory"; backups and other state are unspecified.
  The app is signed and notarized.
- **Design:** The guard script lives at `~/.nakama/bin/nakama-hook`; the helper at
  `/Applications/Nakama.app/Contents/MacOS/nakama`.
- **Issues:**
  1. Two homes (`~/Library/Application Support/<bundle id>/` and `~/.nakama/`) need a rule for what
     goes where.
  2. Unix socket paths are limited to 104 bytes on macOS. `~/Library/Application Support/<bundle id>/`
     plus a long user name and bundle id can come close.
  3. The bundle id is not chosen, and it fixes the support directory path.
  4. Editing other tools' configs and reading their transcripts rules out the App Sandbox; the spec
     implies but does not say so.
- **Proposal:** `~/.nakama/` for files other tools reference (the guard script and, to keep the path
  short, the socket); the support directory for the database, backups and logs. A bundle id decided in
  M1 (renamed if the name probe says so). Not sandboxed, stated in PRD 17.
- **Answer (2026-11-27):** Split by role: `~/.nakama/` for what other tools reference (guard script, socket at `~/.nakama/nakama.sock`); `~/Library/Application Support/dev.atlow.nakama/` for the database, backups and logs. Bundle identifier `dev.atlow.nakama`. Not sandboxed.

### Q9 · Guard script details

- **Spec:** Hooks are wrapped in a guard that `exec`s the helper, so `$PPID` is Claude Code.
- **Design:** Hook commands call a guard script, which `exec`s the helper. Backups are named
  `settings.json.nakama-backup` next to the file. The sample hook list omits `PostToolUseFailure` and
  `StopFailure`.
- **Issues:**
  1. Claude Code runs the command through a shell, which runs the script, which `exec`s the helper.
     Whether the helper's parent is still Claude Code depends on the shell `exec`ing the script
     itself (common for a single command, but not guaranteed). If not, the helper must walk up past
     shell processes to find the agent.
  2. One sibling backup name is overwritten by each write, so "back up before every write" keeps
     only the latest. A timestamped backup in the support directory keeps history.
  3. The spec's hook table also includes `PostToolUseFailure` and `StopFailure`.
- **Proposal:** Measure (1) in INS-P1 and have the helper skip shell ancestors if needed; keep
  timestamped backups in the support directory and show the latest in the review screen; register all
  hooks from the spec's table.
- **Answer (2026-11-27):** Backups: a single sibling file per config (`<file>.nakama-backup`), as designed, rewritten before every write. The parent-PID question is measured in INS-P1, and all hooks from the spec's table are registered.

### Q20 · Supported macOS versions and architectures

- **Spec:** macOS only, signed `.dmg`.
- **Issue:** The minimum macOS version sets the WebKit version (CSS and JS features the UI may use)
  and which login item and notification APIs exist. Apple Silicon only or universal is not stated.
- **Proposal:** macOS 14 or later, Apple Silicon and Intel (universal) unless the build cost is high,
  then Apple Silicon only.
- **Answer (2026-11-27):** macOS 15 Sequoia or later, Apple Silicon only.
- **Answer (2026-12-02):** macOS 26 or later, Apple Silicon only. Raised from macOS 15 so the UI
  can use Safari 26 WebKit features, starting with CSS anchor positioning (the tooltip).

### Q28 · Inherited environment and other agents using Claude Code's hooks

- **Spec:** Hooks in `~/.claude/settings.json` report Claude Code sessions; the helper captures
  `CLAUDE_CODE_MESSAGING_SOCKET` from its environment.
- **Issues (found in prior art):**
  1. Background jobs and daemon workers (`CLAUDE_JOB_DIR`) and agents a session starts inherit the
     session's environment, including `CLAUDE_CODE_MESSAGING_SOCKET`. Nakama could attribute their
     events to the wrong session, or message the wrong session.
  2. Other CLIs (Devin, Cursor, Grok and more) import `~/.claude/settings.json` hooks, so Nakama's
     hooks fire for them and would show them as Claude Code sessions.
  3. `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB` can remove variables from hook processes.
- **Proposal:** Skip background jobs. Recognize importing CLIs by their environment markers and
  report them under their own source (they are sessions the user may want to see) rather than as
  Claude Code; skip them where the payload is not Claude's. Trust an inbox socket only when it belongs
  to the hook's own session. Treat scrubbed variables as missing (messaging unavailable).
- **Answer (2026-11-28):** Show everything that ran the hook, and mark which tool it is: Claude Code, a Claude Code background job, another agent that imports the hooks (by name), or an unknown tool. Nothing is skipped. Inherited socket paths are still not trusted.

### Q29 · A "done, not yet seen" state

- **Spec:** Four statuses; Idle means the turn finished and nothing is blocked.
- **Prior art:** Orca ranks sessions as Needs you, then recently finished and not yet looked at, then
  Working, then stale, then Idle.
- **Issue:** On Home, a session that just finished its task looks the same as one idle for hours,
  though the first usually wants a look.
- **Proposal:** Keep the four statuses (the status machine is settled), and add a presentation-only
  "finished, not yet seen" marker on Idle sessions whose turn ended since you last opened them, used
  for ordering on Home and in Agents. It never drives the badge or notifications.
- **Answer (2026-11-28):** Yes: an **Unread** state for sessions not waiting on you whose agent posted a message you have not seen. It is layered on Idle (the status machine is unchanged), clears when you open the conversation, send a new prompt, or mark it read, and never drives the menu bar badge. Its look is a design task (SHL-D2).

### Q30 · Size limits on the wire

- **Spec:** "Limits live in the schema (preview lengths, log size, batch size) and are enforced at
  validation."
- **Issue:** Nakama is local-only, and its producers are the user's own agents. Rejecting an event
  because a field is long (a long question, a big plan, many options) drops a legitimate event and
  leaves the session's status wrong, with no benefit in exchange.
- **Answer (2026-11-29):** No size-based rejection: validation checks structure, not length. The
  helper truncates only the two preview fields (the prompt preview and the last message preview);
  the full text stays in the transcript. Fields the user may act on travel in full. A single 16 MiB
  line cap protects memory, and a line over it is rejected and logged loudly. The UI truncates for
  display.

### Q31 · Button and target size: 36 px (design) or 44 px (spec)

- **Spec:** "Text contrast at least 4.5:1, targets at least 44 px" (visual language; PRD 06, FR-15).
- **Design:** Buttons are 36 px tall (secondary and primary buttons, segmented controls), the Connect
  button and the composer's Send are 40 px, and sidebar rows are 40 px. Only the sidebar toggle is
  44 px.
- **Issue:** Following the boards gives most targets under 44 px; following the spec makes buttons
  visibly larger than designed. FND-4 ships `.btn` at the design's 36 px until this is answered.
- **Proposal:** Keep the 36 px visible button and give every control a hit area of at least 44 px
  (padding or a transparent `::before` that extends past the visible edge, without overlapping
  neighbours). Rows and toggles that are 40 px grow to 44 px.
- **Blocks:** SHL-1.
- **Answer (2026-11-30):** As proposed. Buttons stay 36 px tall as designed; every control gets a
  hit area of at least 44 px (padding or a transparent `::before` past the visible edge, never
  overlapping a neighbour); 40 px rows and toggles grow to 44 px.

### Q26 · pnpm Cargo support

- **Spec:** "pnpm as the single entry point … `cargo.enabled` … Documented, experimental."
- **Issue:** I could not confirm this feature from what I know of pnpm; it may be very recent or
  named differently. The FND-P1 probe settles it either way, and the spec already names the plain
  Cargo fallback.
- **Proposal:** No change and no decision needed; FND-P1 runs first.
- **Answer (2026-11-28, FND-P1):** The feature exists (Cargo support since pnpm 12.4, toolchain installs since 12.11) and works for Nakama's layout; see [the probe](probes/FND-P1-pnpm-cargo.md).

### Q32 · Event retention and exact replay

- **Spec:** "Session state can be rebuilt by replaying stored events through the reducer, and the
  result equals the stored state" (PRD 03, FR-6). "Retention: events 30 days, ended sessions 7 days
  after ending" (FR-7).
- **Issue:** The reducer needs a session's whole history: an old `session.started`, an old
  `turn.failed` or a fact set once (title, working directory) still decides today's state. A session
  that stays open longer than the retention period loses its oldest events, and replaying what is
  left no longer equals the stored state. The store (ING-2) replays all stored events, so a rebuild
  after retention would silently change such sessions.
- **Options:**
  1. Delete events by session, not by age: a session's events go when the session itself is
     deleted (7 days after it ends). An open session keeps its whole history, however old.
  2. Checkpoints: before deleting a session's old events, store its state as of the newest deleted
     event; replay starts from the checkpoint. Exact, but adds a table and a second replay path.
  3. Accept it: FR-6 holds only while all of a session's events are kept.
  4. The `sessions` row is the source of truth and events are a recent log, deleted by age. No
     feature reads old events: conversations come from transcripts, Stats from git and GitHub, usage
     from its own table. Facts set once are kept as plain columns on the session, so they outlive
     their events, and a rebuild replays the kept events on top of them.
- **Proposal (ING-2):** Option 1.
- **Answer (2026-11-29):** Option 4, with events kept **7 days** by age (configurable).
  - The `sessions` row is the source of truth; events are a recent log for ordering, deduplication
    and repair.
  - Facts set once (title, working directory, start time, transcript path) are plain columns on
    `sessions`, so they survive when the events that set them are deleted.
  - A rebuild (for example after a stored-state format change) replays the kept events on top of
    those columns. A session active within the last 7 days still has its latest turn, so its status
    comes out right. A session still running but silent for longer loses its status until its next
    event.
  - FR-6 now reads: a rebuild equals the stored state for every session whose events are all kept.
  - Ended sessions are still deleted 7 days after ending.

### Q33 · Large payloads and the 150 ms stdin budget

- **Spec:** The helper "exits 0 within a few hundred milliseconds in every case" (PRD 04, FR-3).
  HKH-1 set the budgets: 150 ms to read and parse stdin, 100 ms each to connect and write, and a
  400 ms watchdog. Q30 removed the payload size cap.
- **Issue:** A `Write` of a large file carries its content twice (input and response), so its
  `PostToolUse` payload can be many MiB. Measured with the release helper on a 16 MiB `Write`
  payload, 50 runs each, on a 16-core Mac (2026-11-29):
  - written through a pipe, as Claude Code does: 4 of 50 events lost with no added load (load
    average about 40 from other processes), 5 of 50 lost under one busy loop per core (load average
    about 97). Each lost run stopped at the 150 ms stdin budget.
  - read from a file: every event arrived, both times, so parsing is not the bottleneck; moving
    16 MiB through a pipe is.

  A lost `tool.finished` leaves the session showing the tool as running, still Working, until its
  next event.

- **Options:**
  1. Keep 150 ms for every hook. Only multi-MiB payloads are at risk, and the next event repairs
     the session's status.
  2. A larger stdin budget for `PostToolUse` and `PostToolUseFailure` only (for example 300 ms,
     still inside the 400 ms watchdog). Every other hook keeps 150 ms. Costs a large write up to
     150 ms more of the session's time, only when it is that large.
  3. Raise every budget, the watchdog included (for example 300 ms stdin, 600 ms watchdog). Simple,
     but stretches "a few hundred milliseconds" for every hook.
- **Proposal:** Option 2.
- **Blocks:** No task. The helper keeps 150 ms until this is answered.
- **Answer (2026-11-30):** None of the options as listed. The budget follows whether Claude Code
  waits for the hook (the installer's async rule, Q34):
  - **Async hooks** (every non-decision hook except `Stop`, `StopFailure` and `SessionEnd`,
    including `PostToolUse` and `PostToolUseFailure`): Claude Code does not wait for them, so a
    longer budget costs the session nothing. Stdin budget 5 s, watchdog raised to match.
  - **Hooks Claude Code waits for** (`Stop`, `StopFailure`, `SessionEnd`; `PermissionRequest`
    keeps its hold-time limit): 150 ms stdin and the 400 ms watchdog, unchanged. Their payloads
    are small.
  - The helper picks the budget from the hook name with the same rule the installer uses. Goal:
    no event is lost to a budget; the only remaining loss is an async hook cancelled because the
    session exits (Q34) or a killed process.
  - Connect and write for async hooks are raised to 500 ms so a burst past the accept backlog
    still delivers; if a Claude Code version runs an async-installed hook synchronously, that hook
    can take up to 800 ms longer (400 ms more each to connect and to write) when Nakama is down or
    saturated (2026-11-30, review of HKH-7/HKH-8).
  - Built in HKH-8.

### Q34 · Async hooks are cancelled when the session ends

- **Spec:** "Hooks that never return a decision are installed as `async` where Claude Code supports
  it" (PRD 05, FR-11a).
- **Issue:** INS-P1 measured Claude Code 2.1.322 in print mode: every time an async hook fired at
  the end of a session, it was cancelled as the process exited, before it could deliver. That was
  `StopFailure` in four runs (35 ms after it started, in one) and `Stop` in the one logged-in run.
  The sync `SessionEnd` hook completed in every run. The hooks that fire last (`Stop`,
  `StopFailure`, `SessionEnd`) are the ones most likely to be cut off, and losing them leaves a
  session Working or never Ended. They do not sit before a model request, so async buys them
  little.
- **Options:**
  1. Async for every non-decision hook, as written. Accept that the last event of a print-mode or
     exiting session may be lost.
  2. Async for every non-decision hook except `Stop`, `StopFailure` and `SessionEnd`, which stay
     sync (the helper is bounded at 400 ms, and these run after the turn).
  3. Sync for every hook; async only where a hook holds a model request (`UserPromptSubmit`).
- **Proposal:** Option 2.
- **Affects:** INS-8.
- **Answer (2026-11-29):** Option 2, as proposed. `Stop`, `StopFailure` and `SessionEnd` are
  installed sync; every other non-decision hook is `async`.

### Q35 · Hook commands: exec form or a shell command line

- **Spec:** Hooks run the guard script, which `exec`s the helper (PRD 05, FR-5).
- **Issue:** Claude Code 2.1.322 runs a hook's `command` through the user's `$SHELL` (`zsh -c`
  here) unless the entry has `args`, in which case it starts `command` directly with those
  arguments and no shell. INS-P1 measured both: the helper's parent is Claude Code either way. A
  shell command line also reads the user's shell startup file (`~/.zshenv`) on every hook, which
  costs time, and anything it prints goes to stdout, which for `SessionStart` and
  `UserPromptSubmit` is added to Claude's context and for `PermissionRequest` breaks the `{}`
  answer. Which Claude Code version introduced `args` is not known yet.
- **Options:**
  1. Shell form always: `'<home>/.nakama/bin/nakama-hook' Stop`. Works on every version.
  2. Exec form (`"command": "<home>/.nakama/bin/nakama-hook", "args": ["Stop"]`) on versions that
     support `args`, shell form on older ones, chosen by the version-aware plan (INS-8).
  3. Exec form always; versions without `args` are not supported.
- **Proposal:** Option 2.
- **Affects:** INS-2, INS-8.
- **Answer (2026-11-29):** Option 2, as proposed. Hook entries use exec form (`command` plus `args`)
  on versions that support `args`, and a shell command line on older ones, chosen by the
  version-aware plan.
- **Follow-up (INS-2, 2026-11-29):** `args` first shipped in Claude Code 2.1.139 (its changelog:
  "Added hook `args: string[]` field (exec form)"). INS-2 uses exec form from 2.1.139 and a shell
  command line before it. With the version unknown, a fresh Connect writes a shell command line
  (it runs on every version), and entries already installed keep their form (PRD 05 FR-11a).

### Q36 · Backing up and restoring `~/.claude.json`

- **Spec:** Before every write the file is copied to a single sibling backup, which "can be
  restored from Settings" (PRD 05, FR-3).
- **Issue:** Claude Code rewrites `~/.claude.json` many times a day (counters, project state,
  caches, account data), keeps its own timestamped backups (`backups/.claude.json.backup.<ms>` in
  its config directory), and the file is mode `0600` because it holds account data. A Nakama backup
  of it is stale within minutes, and restoring it rolls back everything Claude Code saved since, not
  just Nakama's entry.
- **Options:**
  1. Back up and offer restore as for every other file, with a warning that Claude Code's own
     changes since the backup are lost.
  2. Back it up (mode `0600`) before every write, but do not offer it for restore in Settings;
     Disconnect removes the `nakama` entry structurally. Restore stays possible by hand.
  3. Do not back it up; rely on Claude Code's own backups.
- **Proposal:** Option 2.
- **Affects:** INS-2, INS-7c, MCP-3.
- **Answer (2026-11-29):** Option 2, as proposed. `~/.claude.json` is backed up (mode `0600`) before
  every write but not offered for restore in Settings; Disconnect removes the `nakama` entry
  structurally.

### Q37 · Config files that are not strict JSON

- **Spec:** "Every other byte of the file is preserved (formatting, key order, comments where the
  format allows them)" (PRD 05, FR-2).
- **Issue:** Claude Code's `settings.json` and `~/.claude.json` are JSON, and INS-P1 found no
  comments or trailing commas in the owner's files. Claude Code rewrites both in
  `JSON.stringify` form at times, which would drop comments anyway. The span-guided splice INS-P1
  recommends is simplest with a strict JSON parser, and the probe's parser refuses anything else.
  The spec does not say whether a file with comments or trailing commas should be edited or
  refused.
- **Options:**
  1. Refuse: Connect shows that the file is not plain JSON and writes nothing.
  2. Accept JSONC: the parser skips comments and trailing commas, and the splice keeps them, as
     FR-2 allows. Costs a slightly larger parser and corpus.
  3. Accept JSONC for OpenCode's config (where it is common) and refuse for Claude Code's files.
- **Proposal:** Option 3; Claude Code's own writes would remove comments anyway.
- **Affects:** INS-1.
- **Answer (2026-11-29):** Option 3, as proposed. JSONC is accepted for OpenCode's config only;
  Claude Code's files must be strict JSON, and Connect refuses one that is not.

### Q38 · AC-1 when Claude Code rewrites a file

- **Spec:** "Connect then disconnect yields files byte-identical to the originals" (PRD 05, AC-1).
- **Issue:** INS-P1 saw Claude Code rewrite `~/.claude.json` on many saves (reordering its top-level
  keys) and `settings.json` during its startup migrations (as `JSON.stringify` plus a final
  newline, dropping values it considers invalid). If either happens between Connect and Disconnect,
  the original bytes are gone and no editor can bring them back.
- **Options:**
  1. AC-1 as written, tested only with no write by Claude Code in between; say nothing about the
     other case.
  2. AC-1 as written, plus: after a write by Claude Code, Disconnect yields the file as Claude Code
     last wrote it with only Nakama's entries removed (a container Nakama filled may keep its
     original two-line empty form).
  3. Restore the backup when the file has not changed since Connect, otherwise remove structurally.
- **Proposal:** Option 2.
- **Affects:** INS-1, MCP-3.
- **Answer (2026-11-29):** Option 2, as proposed. AC-1 holds as written with no Claude Code write in
  between; after one, Disconnect yields the file as Claude Code last wrote it with only Nakama's
  entries removed.

### Q39 · An MCP server named `nakama` that is not Nakama's

- **Spec:** "The MCP server entry is named `nakama`" (PRD 05, FR-4).
- **Issue:** The user may already have a server named `nakama` (an older install from a different
  path is still Nakama's and is repaired; this is a server Nakama did not write). Nothing says what
  Connect does then. Replacing it would break the user's server; Disconnect would later remove it.
- **Options:**
  1. Refuse: Connect shows that the name is taken and writes nothing for the MCP target (the hooks
     target still connects).
  2. Use another name (`nakama-app`) when `nakama` is taken, recorded in the marker.
  3. Ask in the review screen whether to replace it.
- **Proposal:** Option 1.
- **Affects:** MCP-3.
- **Answer (2026-11-29):** Option 1, as proposed. If a server named `nakama` exists and is not
  Nakama's, Connect shows that the name is taken and writes nothing for the MCP target; the hooks
  target still connects.

### Q40 · An invalid setting stops every hook

- **Spec:** Nakama reports managed settings that block hooks (PRD 05, FR-7) and checks its entries
  on launch (FR-6).
- **Issue:** In INS-P1, a `settings.json` with two invalid values elsewhere in the file (`tui`, and
  a marketplace `source`) made Claude Code 2.1.322 log "Using raw settings … due to validation
  failure", and none of the hooks ran, Nakama's included. Nakama's entries were present and correct,
  so its verify step would call the integration healthy while no session reports. Which invalid
  values have this effect was not explored.
- **Options:**
  1. Document it only.
  2. Health check: a Claude Code process that is running but has sent no event for a while marks
     the integration "not reporting", with a hint to check `/doctor` for settings errors.
  3. Validate `settings.json` against Claude Code's settings schema before Connect and on launch,
     and report invalid values.
- **Proposal:** Option 2; the schema is Claude Code's and changes with its versions.
- **Affects:** INS-4.
- **Answer (2026-11-29):** Option 2, as proposed. A running Claude Code process that sends no event
  for a while marks the integration "not reporting", with a hint to check `/doctor` for settings
  errors.
- **Follow-up (INS-9, 2026-12-01):** "Running" and "a while" are made concrete without reading
  any process's arguments or Claude Code's files. Every session fires `SessionStart` as its process
  starts (ING-P1), so an agent that has run for two minutes with no batch at all arriving since it
  started is not reporting. Only agents started since the app's start or the last Connect or
  repair are judged, so a launch never begins with an alarm. Only sessions count: Claude Desktop's
  agents, and a terminal's `claude` with a controlling terminal whose parent is a shell (an MCP
  server or a script's `claude -p` is left out). A batch of an ignored session's events still
  counts as arriving. With no Claude Code running, or no ingest server, nothing is judged. A
  `claude` subcommand typed at a prompt, or a session left at its trust prompt, can still look
  silent, so the status says Claude Code _may_ not be reporting and names what to check (`/doctor`,
  and `disableAllHooks` in a project's settings) rather than a cause.
- **Follow-up (2026-12-02):** A script's `claude` is told apart by its process group. A shell at
  a prompt has job control, so it starts each command line as a process group of its own, led by
  its first process. A script's commands join the script's group. A terminal `claude` is judged
  only when its parent is a shell and it leads its own group. Checked with zsh and bash at a
  prompt: `claude`, `claude | cat` and an `exec` wrapper lead their group. `bash script.sh`,
  `./script.sh`, `sh -c 'claude …; …'`, `echo … | claude -p` and a wrapper script without `exec`
  do not. `sh -c 'claude …'` with a lone command still looks typed, because `sh` runs it in its
  own place. A wrapper script without `exec` is indistinguishable from any other script, so its
  sessions are no longer judged: the check errs toward saying nothing. Only zsh, bash, sh, dash,
  ksh and tcsh were checked. Other shells on the list (pwsh, nu, elvish) may not start a job in a
  group of its own; a `claude` typed there is then not judged, the same safe direction.

### Q49 · How long before a silent session is stale, and is a stale end final

- **Spec:** "Sessions with no PID and no events for a configurable period are marked Ended as
  stale" (PRD 03, FR-16). "Ended has no way out except a newer `session.started`" (FR-8).
- **Issue:** FR-16 gives no default for the period. A session with no PID is one nothing can
  watch, so silence is the only signal, and a quiet session looks the same as a dead one. If a
  stale end were final under FR-8, a session that was only quiet would stay Ended while it works
  again, and retention would delete it 7 days later while it was still in use. The Claude Code
  helper always sends a PID, so today only other producers' sessions can go stale. Liveness
  (ING-5) watches the rest.
- **Options:**
  1. A short period, such as 1 hour: Home clears quickly, but a session left open over lunch
     reads Ended.
  2. 1 day: a session nobody touched for a day is stale; one used daily never is.
  3. A week, matching retention: stale sessions linger on Home for days.
- **And for the end itself:**
  1. Final, as FR-8 says for every end.
  2. Soft: any event newer than the stale end revives the session; an end from a hook stays
     final.
- **Proposal:** 1 day (option 2), configurable, and a soft end. ING-6 builds this: the synthetic
  `session.ended` has reason `stale`, and the reducer lets any newer event revive the session.
- **Affects:** the reducer (`reducer/state.rs`), ING-6 (`retention.rs`), PRD 03 FR-8 and FR-16.
- **Answer (2026-12-01):** As proposed. A session with no PID is ended as stale after 1 day
  without an event (configurable); the synthetic `session.ended` has reason `stale`, and any event
  newer than a stale end revives the session. An end from a hook stays final. PRD 03 FR-8 and
  FR-16 say so.

### Q45 · Desktop and the terminal run different Claude Code versions

- **Spec:** The installer reads "the installed Claude Code version" and installs only the hooks it
  supports (PRD 05 FR-11a).
- **Issue:** Claude Desktop runs its own bundled Claude Code (2.1.331 in HKH-P1's capture), apart
  from the terminal's (2.1.332 the same day). Both read `~/.claude/settings.json`, so one hook plan
  serves two versions that update on their own schedules. Hook payloads carry no version, and
  `CLAUDE_CODE_EXECPATH` was in no record. Desktop's version shows only in its running agents'
  executable path, under Desktop's private folder.
- **Options:**
  1. Plan for the terminal's version only. Desktop is rarely far behind.
  2. Plan for the lower of the two. Learn Desktop's from a running Desktop agent's executable path
     (from the process table, without reading Desktop's files), and from the helper's own parent
     when a Desktop hook runs.
  3. Install only hooks supported by every version still supported, with no version gate.
- **Proposal:** Option 2. When Desktop's version is unknown, fall back to option 1.
- **Affects:** INS-8.
- **Answer (2026-12-01):** As proposed, together with Q51. The plan holds for the older of the
  two versions. The terminal's is the `claude` the user runs (`~/.local/bin/claude`, then `PATH`
  order), or an older terminal agent still running; Desktop's comes from its running agents'
  executable paths. When Desktop runs no agent, the terminal's version decides alone. The review
  and the status name the version and where it was read.
- **See also:** Q59 changes how the terminal's install is found. Without the native installer,
  the newest install found decides, even when the app has the shell's `PATH` and `PATH` order
  would name another, and the hook form follows the oldest install found.

### Q51 · What the launch check changes when Claude Code's version changes

- **Spec:** The plan installs the hooks the installed Claude Code supports, "retiring entries for
  hooks an older version rejects" (PRD 05 FR-11a). On launch, Nakama repairs its own entries
  silently and records it (FR-6, INS-4).
- **Issue:** INS-8's first draft repaired version changes silently. On every existing install's
  first launch, that added hooks the user never reviewed (the four of HKH-P1b) and rewrote every
  entry into exec form. That goes past FR-6's "Nakama's entries brought up to date", and Q45 (which
  version decides) has no answer yet. Two related choices need the same sign-off:
  - Claude Code before 2.1.101 ignores the whole `settings.json` when it finds an event name it does
    not know, so a single hook too new for it voids every setting in the file.
  - The version may be unknown (no launcher found, no agent running).
- **Options:**
  1. Repair every version change silently, as in the first draft.
  2. **Additions wait for review; safety removals happen on their own.** A hook every reader now
     has, a hook Nakama took out that is back, or exec form now available makes the status "needs
     attention" ("Review and reconnect"). The reviewed Connect adds it. A hook an older reader lacks,
     and exec form a reader cannot run, are taken out at launch, with a backup, recorded and named in
     the status. The integration stays connected, and the marker keeps the retired hooks so the
     Connect can put them back.
  3. Change nothing at launch; report every version change and leave all of it to Connect.
- **Proposal:** Option 2, with three more rules:
  - **Oldest supported version: 2.1.101.** With an older reader the version counts as unknown:
    nothing installed changes, and the status names that Claude Code and asks for an update.
  - **Unknown version.** A fresh Connect plans for 2.1.101, the conservative set: no
    `PostToolUseFailure`, and shell form. Entries already installed keep their form (FR-11a).
  - **Q45.** The plan holds for the older of the terminal's and Desktop's versions. The terminal's
    is the `claude` the user runs (`~/.local/bin/claude`, then `PATH` order) or an older running
    agent, not every install found. The review and status name the version and where it was read.
- **Affects:** INS-8, Q45.
- **Answer (2026-12-01):** As proposed. New hooks and exec form wait for a reviewed Connect (the
  status needs attention); hooks an older reader lacks, and exec form it cannot run, are taken out
  at launch on their own and reported, and come back through a Connect. 2.1.101 is the oldest
  supported version: an older reader counts as an unknown version and is named in the status. An
  unknown version gets the conservative set (that of 2.1.101). The version that decides follows
  Q45's answer.

### Q52 · Which turns clear Unread

- **Spec:** Unread "clears when you send the session a new prompt (from anywhere, through
  `UserPromptSubmit`)" (PRD 03, FR-18b). The plan's ING-8 says "clear on the next
  `turn.started`".
- **Issue:** Not every `turn.started` is your prompt. When background work finishes after a turn
  ended, Claude Code starts a turn of its own, whose `UserPromptSubmit` prompt is a
  `<task-notification>` block (Q48). If that turn clears Unread and then ends without a message of
  its own (or fails), the reply you never saw stops showing as Unread, though you did nothing.
- **Proposal:** Only your prompt clears it: a `turn.started` that is not a `<task-notification>`
  turn, or a session start (a resume) or end. A `<task-notification>` turn shows Working while it
  runs, as any turn does, so the session is not Unread meanwhile; when it ends with a message, that
  newer message is Unread; when it ends without one, or fails, the earlier unseen message is Unread
  again. A turn counts as "finished with a message" only when `turn.finished` carries a non-blank
  last message. Built this way in ING-8.
- **Affects:** ING-8, HOM-5.
- **Answer (2026-12-02):** Accepted as proposed.

### Q53 · One Needs you card per session, or per wait

- **Spec:** "Needs you cards, oldest first. Each shows the kind (Permission or Question) and wait
  time, project, launching app, session title" (PRD 07 FR-3). The Needs you count is a count of
  sessions (FR-2).
- **Issue:** Since HKH-3 a session can wait on you more than once at a time: its main agent and
  each of its sub-agents (`SessionSummary.attentions`). Each wait is its own ask with its own
  answer (PRD 09 answers one at a time). FR-3 does not say whether a session with two waits shows
  one card or two.
- **Options:**
  1. One card per session, showing its oldest wait; the others show once it is answered.
  2. One card per wait, ordered by when each began, a sub-agent's tagged "Sub-agent". The count
     card still counts sessions.
- **Proposal:** Option 2, so every ask is visible and answerable in place. HOM-3 builds it; with
  option 1 the change is to keep only each session's first wait.
- **Affects:** HOM-3, RPL tasks that answer from Home.
- **Answer (2026-12-02):** Option 2, as proposed: one card per wait, a sub-agent's tagged
  "Sub-agent"; the Needs you count still counts sessions.

### Q54 · Closing a permission prompt nobody reported answering

- **Spec:** A permission's attention closes on its call's events, a new prompt or a turn end
  (Q7). Claude Code fires no hook when the user answers a prompt: Allow shows only as the call's
  `PostToolUse`, when the tool finishes, and Deny or Esc show nothing (HKH-P1).
- **Issue:** After Allow on a long command the session stays Needs you for as long as the command
  runs. `Notification` (`permission_prompt`) fires 6.0 to 6.2 s after `PermissionRequest`, and
  only while the prompt is still open (HKH-P1, HKH-P1b), so a prompt with no reminder well after
  6 s was answered. Several things are not settled by the probes:
  1. A prompt answered after its reminder (the user took longer than 6 s) still has no signal
     before the tool finishes.
  2. The reminder carries only `prompt_id`, so it joins the newest open request of its prompt. A
     main agent and a background sub-agent each with a prompt open at once (never captured) could
     leave the other one looking unreminded.
  3. `AskUserQuestion` gets the same reminder, but whether every question still open at 6 s gets
     one was not checked, and a question is often open for minutes.
  4. Whether the reminder hook is installed and runs is known from the installer, not per
     session: a project's `disableAllHooks` stops every hook, so no prompt is seen there either.
  5. After Deny or Esc the turn stops with no hook at all, and an answer cannot tell Deny from
     Allow. So a denied or dismissed prompt reads Working once answered, not Idle, until the next
     prompt or turn end; if the user walks away, it stays Working (seen on the HKH-P1 `cli-esc`,
     `desktop-deny` and `desktop-esc` timelines). Before, it stayed Needs you instead.
- **Proposal:**
  1. The backend writes `attention.resolved` with `no_reminder` for a permission from
     `PermissionRequest` tied to its call, 8 s after the request, when no reminder joined it; the
     reducer lets it close the wait only while no reminder joined it, so a late reminder reopens
     it in any arrival order.
  2. Only while the installer's health says Nakama's `Notification` hook is installed and hooks
     are not blocked. Off until the app has checked.
  3. Leave `AskUserQuestion`, MCP forms (no reminder at all) and end-of-turn questions out.
  4. Accept points 1, 2 and 5 of the issue as limits: point 1 is today's behavior, point 2 needs
     a capture first, and point 5 has no signal to tell Deny from Allow (Working is closer to the
     truth than Needs you for a prompt nobody is looking at).
  5. SHL-4 (notifications, Q47's grace): a wait closed this way opened at least 8 s earlier, so a
     grace shorter than that has already notified for it, which is right: the prompt was real.
     Its closing only withdraws that notification, like any closed wait; `no_reminder` marks it
     if SHL-4 needs to tell.
- **HKH-9 (2026-12-02):** proposals 1 to 3 are built (`crate::answered`); 4 and 5 stand. The
  answer is scheduled whether or not the switch is on yet, and written only while it is, so a
  prompt waiting at launch, or arriving before the app's first check, is answered once it turns on.
- **Answer (2026-12-02):** accepted as proposed.
- **Affects:** HKH-9, SHL-4, Q7.

### Q55 · What a notification says

- **Spec:** "A native notification fires once when a session enters Needs you, naming the session
  and the ask" (PRD 06, FR-6). Nothing says what "naming the session" means for a session without a
  title, or how the ask is worded.
- **Issue:** Most terminal sessions have no title, and Home names those by their latest prompt,
  whose text an app may have padded with blocks that are not the user's (Home strips them).
  macOS shows a title, a subtitle and about four lines of body.
- **Options:**
  1. Title: the session's title, else its project folder's name, else "Untitled session" (as
     Home). Subtitle: the project folder's name, under a title of the session's own. Body: the ask,
     on one line: "Permission for Bash: cargo test", "Permission for Bash", the agent's own
     permission message, else "Asks for permission"; a question's text ("Asked a question" when it
     is blank); an MCP form as "server: question"; a sub-agent's prefixed "Sub-agent · ". Cut at 80
     characters for the title and 240 for the body. The default sound.
  2. As 1, with the latest prompt as the title of an untitled session, as Home shows it.
  3. A fixed title ("Needs you") with the session and the ask in the body.
- **Proposal:** Option 1. A folder name reads well in a banner and leaks nothing of the prompt
  onto the lock screen; the sound can be turned off per app in System Settings. The body (a
  command or a question's text) shows on the lock screen only as macOS's Show previews setting
  allows, which is When Unlocked by default.
- **Affects:** SHL-4 (built as option 1).
- **Answer (2026-12-02):** Accepted as proposed.

### Q56 · When a notification fires, stays quiet and goes away

- **Spec:** "It does not fire again for the same attention, and never for Idle" (FR-6);
  "Entering Needs you produces exactly one notification per attention" (AC-4).
- **Issue:** Several cases are not covered:
  - Nakama starts while sessions already wait (after a restart, at login).
  - A wait starts while Nakama's window is in front.
  - A wait closes while its notification is still in Notification Center.
  - Claude Code reminds of a permission prompt after a minute (`Notification`
    `permission_prompt`).
  - A session waits on its main agent and a sub-agent at once.
- **Options for each:**
  - Startup: (a) announce every open wait; (b) announce only waits that started after Nakama did.
  - Window in front: (a) post as usual; (b) post to Notification Center without a banner;
    (c) post nothing, and never post that wait later.
  - Closed wait: (a) leave it; (b) withdraw it.
- **Proposal:**
  - Startup (b): the menu bar count shows the older waits, and a restart would otherwise announce
    each wait a second time.
  - Window in front (c): the window already shows the wait.
  - Closed wait (b): Notification Center then holds only waits that are still open. At launch,
    notifications left from an earlier run whose wait is closed are withdrawn too.
  - A reminder is no new wait: the reducer joins it to the wait it reminds of (HKH-3), so it
    posts nothing.
  - The main agent and a sub-agent each get one notification: each is one attention.
  - A notification is never repeated while its wait stays open: no timed reminders.
- **Affects:** SHL-4 (built as proposed).
- **Answer (2026-12-02):** Accepted as proposed.

### Q59 · Which `claude` the terminal runs, when the app cannot see the shell's `PATH`

- **Spec:** The installer reads "the installed Claude Code version" (PRD 05 FR-11a). Q45's answer
  takes the terminal's from the `claude` the user runs: `~/.local/bin/claude`, then `PATH` order.
- **Issue:** An app started from the Finder or at login gets launchd's minimal `PATH`
  (`/usr/bin:/bin:/usr/sbin:/sbin`), not the shell's. Version managers (nvm, fnm, mise, asdf,
  Volta) put `claude` in folders that only the shell's startup files add to `PATH`. Without the
  native installer, Nakama then found only Homebrew's or `/usr/local`'s `claude`, which may be a
  stale npm install nobody runs, and the plan followed that stale version: it could retire hooks
  the version in use has. Reading the login shell's `PATH` runs the user's startup files, which is
  slow and can have side effects.
- **Options:**
  1. Start the login shell once and use its `PATH` order.
  2. Recognise the version managers' layouts, read only, and take the first install found in a
     fixed order.
  3. Recognise the layouts, and take the newest version among all installs found.
- **Proposal:** Option 3, after the native installer:
  - The native installer's `~/.local/bin/claude`, when it exists, decides alone, as before. It is
    Claude Code's own install, and it updates itself.
  - Otherwise every other install found counts, and the newest version among them decides. The
    order, used only to break ties, is the version managers' installs, then `PATH`,
    `~/.claude/local`, Homebrew and `/usr/local`.
  - The version managers' installs are read one level deep, with at most 64 installs each: nvm's
    `~/.nvm/versions/node/*/bin/claude`, fnm's `node-versions/*/installation/bin/claude` (in
    `~/Library/Application Support/fnm`, `~/.local/share/fnm` and `~/.fnm`), mise's
    `installs/node/*` and `installs/npm-anthropic-ai-claude-code/*`, asdf's
    `installs/nodejs/*`, and Volta's `tools/image/packages/@anthropic-ai/*`. Their shims lead to
    the version manager, not to Claude Code, so they are not read. Their data folders are taken at
    their defaults; an app started from the Finder sees no `MISE_DATA_DIR` or `ASDF_DATA_DIR`
    either.
  - The version is still read only from Claude Code's own layouts or its npm `package.json`, so a
    Node version folder is never taken for Claude Code's.
  - Why the newest: an install left behind stops updating, so the newest is the one most likely
    in use. If it is not, the plan errs toward hooks the older copy lacks, which Claude Code
    2.1.101 and later ignore, instead of retiring hooks the copy in use has. A running agent
    still adds its version (Q45), so an older copy that does run holds the plan back while it
    runs. The review and the status name the launcher that was read.
- **Affects:** INS-8 (`claude_versions.rs`, `paths.rs`); refines Q45's answer. Built as proposed.
- **Answer (2026-12-02):** Accepted as proposed.
- **Refined in review (2026-12-02):** the hook form follows the oldest install found. The newest
  install may not be the one in use: nvm's default Node may be an older one, with a Claude Code
  before exec form (2.1.139), while a newer Node nobody uses has a newer one. A reader without
  `args` cannot run exec form (Q51), so the copy in use would report nothing. So the events follow
  the newest install, since an older reader ignores the extra ones, and the form is exec only when
  every install found has it; otherwise it is a shell command line. Exec form written earlier
  moves back to a shell command line on the launch repair. When the native installer exists, it
  decides the form alone too. Version managers' own defaults (nvm's `alias/default`) are not
  read.

### Q57 · The popover's count when one session has several waits

- **Design:** The SHL-D1 board's notes say the popover's header count "always equals the menu bar
  number". Q53's answer gives one row per wait, so a session whose main agent and a sub-agent both
  wait has two rows, while the menu bar counts sessions (PRD 06 FR-4, AC-3).
- **Issue:** With such a session, the header says one fewer than the rows it shows.
- **Options:**
  1. The header counts sessions, as the menu bar does; the rows can outnumber it.
  2. The header counts rows (waits), and can differ from the menu bar.
  3. The menu bar and the header both count waits.
- **Proposal:** Option 1, as the board's note says: the two numbers stay equal, and the screen
  reader label says "sessions" ("3 sessions need you"). Built so in SHL-5.
- **Affects:** SHL-5.
- **Answer (2026-12-02):** Accepted as proposed.

### Q58 · A question with no options in the popover

- **Design:** The SHL-D1 board shows a question's own options (at most three, single choice, on
  one line) or one "Choose in Nakama" button. It does not draw a question with no options (a
  free-text answer, or an MCP form without choices).
- **Options:**
  1. No answer buttons: the row's Open link (and its title) open the conversation.
  2. One button, such as "Answer in Nakama", that opens the conversation.
- **Proposal:** Option 1: Open already does what the button would, and the row stays shorter.
  Built so in SHL-5; a reply box comes with RPL-5.
- **Affects:** SHL-5, RPL-5.
- **Answer (2026-12-02):** Accepted as proposed.

### Q81 · Ended sessions in the Agents list

- **Spec:** "filter chips (All, Needs you, Working, Idle) with counts" and a live count ("9
  live") (Experience › Agents; PRD 08 FR-1). Home drops a session an hour after it ends and leaves
  the rest to "the store and the Agents list" (PRD 07 FR-5).
- **Design:** The Agents board shows nine sessions, none ended: All 9 and "9 live" are the same
  number, so it does not say whether All includes Ended sessions or what "live" counts.
- **Issue:** Every `/clear` and every closed terminal ends a session, so ended sessions outnumber
  live ones within a day. Leaving them out of the list hides them everywhere once they leave Home,
  and a link to one (a notification, Home's row in its last hour) selects nothing. Showing them
  everywhere buries the live ones.
- **Options:**
  1. All shows every session the store keeps, Ended ones last (most recently ended first), and
     counts them; the status chips never show them; "N live" counts the sessions that have not
     ended. No Ended chip.
  2. As 1, plus an Ended chip after Idle.
  3. The list shows live sessions only; an ended one is reached only by a link to it.
- **Proposal:** Option 1: the four designed chips, nothing hidden, the live sessions first. With
  retention (ING-6) the ended rows stay bounded. Unread sessions are Idle, so they count under Idle
  until CNV-6 adds the Unread chip.
- **Affects:** CNV-2, CNV-6.
- **Answer (2026-12-03):** Option 2, with an Ended chip after Idle. Built so in CNV-2.

### Q83 · Placing a session by the folders its tool calls name

- **Spec:** A session belongs to the folder it was started in. A Claude Desktop session started
  outside any repository joins the first repository among the `cwd`s of its current run (PRD 07
  FR-5); every other session stays on its project folder's card.
- **Issue:** A Desktop session started from a chat with no folder starts in a per-session folder
  and reaches repositories by absolute paths only: `cd /abs/repo && …` in Bash, and Read, Edit,
  Write, Glob and Grep with absolute paths. The repository is not one of the session's folders, so
  Desktop puts the shell back in the per-session folder after every command, and every hook's
  `cwd` is that folder. Home never sees the session in the repository and shows it on a card of
  its own. A terminal session started in a folder in no repository (the home folder, `~/notes`)
  that works by absolute paths has the same problem, and so does a `claude -p` started from the
  per-session folder.
- **Options:**
  1. Read the folders tool calls name, for Desktop sessions only, as today's rule.
  2. Read them for every session whose project folder is in no repository, whatever started it.
- **Proposal:** Option 2. The rule:
  1. **Folders a call names.** The helper reads them from `PreToolUse`'s `tool_input` and sends
     them in `tool.started`'s `folders`:
     - Read, Edit, MultiEdit and Write: the folder holding `file_path`. NotebookEdit: the folder
       holding `notebook_path`, that tool's name for it.
     - Glob and Grep: `path` itself, the folder searched. A Grep `path` that names a file resolves
       from the file up, to the same repository.
     - Bash: the folder of each `cd <folder>` at the start of the command, or right after `&&`,
       `;` or a newline. A `;` or newline inside quotes or a comment starts nothing, and the scan
       stops at a here-document (`<<`). The folder must be one plain word or one quoted word,
       followed only by the end of that command (`;`, `&&`, `||`, `|`, `)`, a newline, a comment,
       or the end).
     - Only absolute paths count, read as written. Nothing is expanded or run, so these name no
       folder: a relative path, `~`, `$VAR`, a backquote, a backslash, a glob or brace character
       (in a `cd`), and any path with a `..` component. Paths are cleaned lexically only
       (repeated slashes, `.` components, a trailing `/`), and `/` itself names no folder.
     - Other tools (MCP tools, WebFetch, LS, Task, …) name no folder.
     - A call names each folder once and at most 8 (`limits::TOOL_FOLDERS`). The backend reads no
       more than that. The helper sends nothing else from the input: no file contents and no
       other lines of the command.
  2. **Candidates of a run.** These are the hook `cwd`s and the folders calls name, from the
     newest `session.started` on. Each folder is ordered by the first event of the run that
     carried it, by event order (timestamp, then hook precedence), whatever order the events
     arrive in. Folders first carried by the same event are ordered by name, not by where the
     call names them (`cd /z && …; cd /a` ranks `/a` first): the order within one event is not
     kept. A session keeps the 16 folders it worked in most recently, `cwd`s and call folders
     together, as for `cwd`s today. A candidate is looked at as soon as it arrives, so the session
     is placed before newer folders can push it out of the list. Only a candidate still waiting
     behind stuck mounts while 16 newer folders arrive can be lost; the session then joins the
     first repository among those kept. One limit is unchanged: when a run's `session.started`
     arrives after other events of that run, a folder also seen in an earlier run is ordered by
     its newest event.
  3. **Placement.** A session whose project folder is in a repository is placed by it, never by
     its calls. Any other session joins the first candidate of its current run that is in a
     repository. That covers Claude Desktop, a terminal, a `claude -p` nested in another
     session's shell, and other agents. Claude's own folders never place a session, whether the
     candidate or the repository it is in lies in them: Claude Code's config folder (`~/.claude`,
     and `CLAUDE_CONFIG_DIR` when the app sees it set) and Claude Desktop's support folder
     (`~/Library/Application Support/Claude`). A session reads skills, memory and plugin files
     there before it works in its repository, and plugin marketplaces are git clones there.
     Neither do folders the ignore list matches (PRD 03 FR-18), as the list is when the session
     is placed; they are passed over, not waited for. Today's rules all hold: it waits on its own card while an
     older candidate has not been looked at, passes over unreadable folders and stuck mounts
     after 10 seconds, and once on a repository's card stays there until a resume changes its
     project folder. A placement made through another folder is saved, so a restart keeps it.
     Resolution stays on the resolver threads, off the ingest path.
- **Trade-off:** Covering every session follows the maintainer's "regardless of how Claude started
  it". It places a terminal session started in `~` that works in `~/code/app`, and a `claude -p`
  run from a Desktop per-session folder, which a Desktop-only rule would leave on a card of their
  own. The cost: a session in a plain folder that touches a repository in passing (one Read of
  another project's README, a `cd` to look around) moves to that repository's card for good,
  until a resume moves its project folder. A session that never names a folder in a repository
  stays on its own card, so a `~/notes` session that only reads and edits notes stays on `notes`.
  Nested sessions are no longer an exception: they are placed by the same rule, so a saved
  placement is kept when a session is later found nested. Sessions started in a repository are
  unaffected.
- **Affects:** PRD 04 FR-7 (the helper), the schema (`tool.started`), PRD 07 FR-5 (Home ›
  Projects).
- **Answer (2026-12-03):** Nakama should attribute such a session to the relevant repository,
  regardless of how Claude started it. Built as proposed. The stored state's shape is unchanged:
  the folders join the session's existing list of folders worked in. Events stored before this
  change name none, so a rebuild gives the same states, and saved placements keep their format.

### Q8 · Quick replies to `AskUserQuestion`

- **Spec:** Quick replies "answer Desktop's next-step questions and `AskUserQuestion` prompts" by
  sending the option as a message. Messages "arrive between tool calls if busy".
- **Issue:** `AskUserQuestion` blocks inside a tool call waiting for the user's choice. A peer
  message likely queues until after the tool call, so it would not answer the question.
- **Proposal:** RPL-P3 tests it. If it does not work, quick replies apply only to Desktop's end-of-turn
  questions, and `AskUserQuestion` cards say to answer in the session.
- **HKH-P1b (2026-11-30):** `AskUserQuestion` also fires a `PermissionRequest` for the same call
  (2 to 5 ms after `PreToolUse`). It is the same question: RPL-1 does not hold it, and RPL-2
  offers its options, never Allow or Deny. Allowing it would answer nothing. (Overridden by
  [Q84](#q84--answering-askuserquestion-through-the-permission-hook): allowing it with
  `updatedInput` holding `answers` answers it, confirmed by RPL-P4; RPL-5 adds it.)
- **RPL-P3 (2026-12-03):** a peer message with an option's text does not answer `AskUserQuestion`,
  in either launcher. It queues behind the open question and arrives in the same turn after the
  user answers or dismisses it, so Claude reads it as a peer's note
  ([RPL-P3](probes/RPL-P3-askuserquestion.md)).
- **Answer (2026-12-03):** the proposal's fallback. Quick replies by message apply to end-of-turn
  questions only (Desktop's next-step questions, a question in Claude's text). An
  `AskUserQuestion` card shows its options with "Answer in the session" and Open conversation.
  [Q84](#q84--answering-askuserquestion-through-the-permission-hook) (answered 2026-12-03,
  confirmed by probe RPL-P4 on 2026-12-04) answers it through the permission hook instead; until
  RPL-5 ships, the card says to answer in the session.
- **Affects:** RPL-5, PRD 09 FR-14 and FR-15.

### Q82 · Who holds the permission hold time: the app or the helper

- **Spec:** "The helper holds a `PermissionRequest` for a short window (default 20 seconds,
  configurable)"; PRD 09 FR-1 puts the setting in Settings, and FR-4 has the card show the
  remaining hold time. Q2: the helper's time limit for `PermissionRequest` is "the hold time plus
  a margin".
- **Issue:** Settings live in the app, but the helper is a separate process started by Claude
  Code for each hook, and it must pick its time limit before it connects. Nothing says how the
  helper learns the hold time the user set, or which side ends the hold.
- **Options:**
  1. The app holds it. The helper waits up to a fixed ceiling (the longest hold Settings offer,
     plus Q2's margin), and says so in the request's `timeout_ms`. The app answers `undecided`
     when the hold the user set ends, and shows the remaining time from its own setting. A
     changed setting takes effect at once, with no file and nothing for the helper to read.
  2. The helper holds it. The app writes the setting to a file next to the socket, the helper
     reads it on every `PermissionRequest` and sends it as `timeout_ms`, and the card counts down
     from that. One more file and format, read in the hook's time budget.
  3. A fixed hold, not configurable: drop "configurable" from the spec.
  4. Hold until the user answers in Nakama or in the session, if Claude Code still shows its own
     prompt while the hook waits (the permission hold probe, RPL-P1, finds out).
- **RPL-P1 (2026-12-03):** Claude Code keeps its own prompt usable during the hold, in Desktop and
  the terminal: the prompt shows at once, and the hook's answer closes it. When the user answers in
  the session, Claude Code stops the hook with `SIGTERM` within about 2 s and the user's answer
  stands. Holds of 5, 20 and 60 s all worked; longer ones and a hold that ends with `{}` after
  waiting were not tried ([RPL-P1](probes/RPL-P1-permission-hold.md)).
- **Proposal (after RPL-P1; superseded by the answer below, which has no cap of Nakama's own):**
  option 4, with option 1's mechanics. Hold until the user answers in Nakama or in the session, up
  to a cap the app owns: 10 minutes, the
  SCH-4 ceiling (`MAX_REQUEST_WAIT_MS`). The helper says so in `timeout_ms`; the app answers
  `undecided` at the cap, and the session goes on asking in its own window. A hold costs the user
  nothing, since the session asks at the same time, so no Settings value is needed in v1. The card
  shows that the session is also asking, not a countdown. If the app hangs, the session waits at
  most the cap; if the app quits or crashes, the connection closes and the helper stops waiting at
  once. Before RPL-1 ships, check that `{}` after a long hold leaves the session's prompt open (row
  P1-8 of the [M3 steps](probes/M3-probe-steps.md); it does, RPL-P4).
- **Whichever option wins** needs three things:
  1. The installer's `PermissionRequest` hook `timeout` is at least the ceiling, so Claude Code
     never kills a helper that is still waiting.
  2. The app clamps a producer's `timeout_ms` to that ceiling, so no producer holds a pending
     decision longer.
  3. The app answers `undecided` a margin before `timeout_ms` passes, so the helper gets an
     answer rather than a timeout, and the app knows the decision is no longer on offer.
- **SCH-4 (2026-12-03):** the wire supports every option: a request carries the producer's
  `timeout_ms`, the app drops it unanswered once that passes or the producer closes the
  connection, and a permission decision can be `undecided`. The app clamps `timeout_ms` to
  `MAX_REQUEST_WAIT_MS` (10 minutes for now, `nakama_schema::limits`), the ceiling this question
  settles.
- **Answer (2026-12-03):** option 4. Nakama adds no cap of its own. The helper holds the
  `PermissionRequest` until the user answers, in Nakama or in the session's own prompt (where
  Claude Code stops the hook with `SIGTERM`). The only other limits are the turn or session ending
  (the helper also stops when its agent process goes away) and Claude Code's hook timeout. There is
  no Settings value, and the card shows no countdown.
  - **Hook timeout:** a command hook's default is 600 s ("Defaults: 600 for `command`", Claude
    Code's hooks reference); the docs name no other default for `PermissionRequest`. An entry's
    `timeout` field ("Seconds before canceling") raises it, and the docs give no maximum. Nakama's
    installed `PermissionRequest` entry sets `timeout` to 86400 (one day), because the default
    would otherwise end the hold at 600 s. That day is a technical ceiling, not a product cap.
    Today `timeout` on Nakama's entries is the user's and stays untouched; RPL-1 makes it Nakama's
    on that entry only.
  - **When the timeout passes:** Claude Code cancels the hook and discards its output, so it makes
    no decision (documented). What `PermissionRequest` then does is not documented. RPL-P1 showed
    the session's own prompt is open for the whole hold, and an answer with no decision leaves it
    as it is, so the session most likely goes on asking in its own prompt. The nearest case is
    tested ([RPL-P4](probes/RPL-P4-askuserquestion-hook.md), row P1-8, 2026-12-04): a hold that ends with `{}` after 20 s left the
    prompt open and usable in both launchers, and the user's answer there decided. The timeout
    itself is not tested.
  - **The app's ceiling:** SCH-4 clamps `timeout_ms` to `MAX_REQUEST_WAIT_MS` (10 minutes). RPL-1
    raises it for permission requests to the hook timeout, or the app would drop a held request
    after 10 minutes while the helper still waits. The helper sends a `timeout_ms` a margin under
    the hook timeout, and the three points under "Whichever option wins" still apply.
- **Affects:** RPL-1 (the hold, the entry's `timeout`, the app's ceiling), RPL-2 (no countdown),
  `nakama_schema::limits`, PRD 09 FR-1 and FR-4. The Settings task adds no hold time.

### Q84 · Answering `AskUserQuestion` through the permission hook

- **Spec:** Quick replies "answer … `AskUserQuestion` prompts" by sending the option as a message.
  RPL-1: the helper never holds `AskUserQuestion`'s `PermissionRequest`, "since allowing it from
  Nakama would answer nothing" (Q8, HKH-P1b).
- **Issue:** RPL-P3 showed a message cannot answer `AskUserQuestion` (Q8), so Nakama has no way to
  answer it. But the question fires `PermissionRequest` with the full question in `tool_input`, and
  the documented allow decision takes `updatedInput`, which replaces the tool's input. The answered
  call's `PostToolUse` shows the shape an answer takes: `tool_input.answers` maps each question's
  text to the chosen label (`{"Which color do you prefer?": "Blue"}`). An allow whose
  `updatedInput` is the original input plus `answers` may make the tool return that answer without
  asking. It is undocumented and untested.
- **Options:**
  1. Nakama does not answer `AskUserQuestion`. Its card shows the options, says to answer in the
     session, and offers Open conversation (Q8's answer).
  2. Hold the question's `PermissionRequest` like a permission (Q82), and answer a picked option
     with allow and `updatedInput` = the original `tool_input` plus `answers`. The question stays
     answerable in the session during the hold, as a permission prompt does.
- **Proposal:** option 2 if the probe rows pass, option 1 until then. Rows Q-6 to Q-9 of the
  [M3 steps](probes/M3-probe-steps.md) test it in both launchers (`m3 hold 3 question:Green --tool
  AskUserQuestion`): the answer taken, an answer that is not an option, the user answering in the
  session during the hold, and an input with the answers alone. Option 2 needs the first three to
  behave in both launchers, and Desktop's question to close when the hook answers. Multi-select
  answers need their own row.
- **Answer (2026-12-03):** option 2 is the chosen way, still to be confirmed by probe RPL-P4 (rows
  Q-6 to Q-9 of the [M3 steps](probes/M3-probe-steps.md), in both launchers). RPL-1 still prints
  `{}` at once for `AskUserQuestion`. After RPL-P4, RPL-5 makes the helper hold its
  `PermissionRequest` with Q82's hold and answer a picked option with allow and `updatedInput` =
  the original `tool_input` plus `answers`. Only this hook answer waited on RPL-P4: RPL-2's Allow
  once and Deny for permissions, and RPL-5's quick replies to end-of-turn questions by message, do
  not need it.
- **RPL-P4 (2026-12-04): confirmed in both launchers** ([RPL-P4](probes/RPL-P4-askuserquestion-hook.md)). Allow with `updatedInput` =
  the call's own `tool_input` plus `answers` (`{"<question text>": "<label>"}`) closes the question
  at once; Claude gets the answer, `PostToolUse` fires with it, and the transcript records the
  hook's decision (`permissionDecision.source: "hook"`). Desktop's question card closes too. Three
  more findings shape RPL-5:
  1. **Any string is taken.** A label that is not an option reaches Claude word for word, as a
     typed answer would. Decided by the user on 2026-12-04: Nakama offers an "Other" answer in the
     user's own words, as Claude Code's own picker does, and a clicked option must be one the
     question offers ([#258](https://github.com/atlowChemi/nakama/pull/258)).
  2. **A malformed input is a denial.** `answers` without `questions` failed the tool's schema and
     counted as the hook denying the call: no `PostToolUse`, and Claude said it could not ask.
     Nakama sends the original `tool_input` with only `answers` set, or `{}`.
  3. **Answering in the session does not stop the hook.** The user's pick wins and the hook's later
     output is ignored, but the hook gets no `SIGTERM` (unlike a held permission, RPL-P1). The app
     ends the hold itself on the call's `PostToolUse` or `PostToolUseFailure`, `Stop`, or the next
     `UserPromptSubmit`.

  A hold that ends with `{}` (row P1-8) leaves the session's own prompt open and usable, and the
  user's answer there decides, in both launchers (Q82).

- **Affects:** RPL-P4, RPL-5 (the helper holds `AskUserQuestion` too), RPL-2 (the question's card gets working option
  buttons), RPL-5, PRD 09 FR-14 and FR-15, Q8.

### Q85 · Messages to sessions that skip permission prompts

- **Spec:** "For sessions that bypass permission prompts, the composer warns that peer messages are
  held for approval and may expire" (PRD 09 FR-12). Nakama posts as an ordinary peer without the
  token (FR-9).
- **Issue:** RPL-P2 showed why they are held. A session that bypasses prompts delivers a peer
  message only when the sender declares the same permission class (`from-mode="bypass"`). Claude
  Code's own sessions declare theirs; Nakama declares none, so every message it sends is held
  (`no-mode-asserted`). A session in the default mode sending one is held too (`mode-mismatch`).
  What happens next depends on the launcher
  ([RPL-P2](probes/RPL-P2-bypass-messages.md)):
  - **Terminal:** a dialog asks the user to deliver or deny it; a `Notification` ("A message from
    another session needs your approval") and a transcript warning line say it is held. The dialog
    closes after `dialogExpiry`, but the message stays held until someone decides.
  - **Desktop:** no dialog and no signal at all; the message expires unseen after `dialogExpiry`
    (5 minutes by default).
    Nakama could get past the hold by declaring `bypass`, but it has no permission mode of its own,
    and that would hand unreviewed text to a session that runs tools without asking.
- **Options:**
  1. Warn and send as a plain peer. Never declare a permission class.
  2. Do not offer the composer for sessions that skip prompts.
  3. Declare the target's class so the message gets through.
- **Proposal:** option 1, and rule out option 3 for good: Nakama never declares a permission class,
  never sends an auth line or the token, and never uses the peer path to ask for a permission
  change. The composer warns before sending, by launcher:
  - **Terminal:** "This session skips permission prompts, so it holds messages from other sessions
    until you approve them in its own window." After sending, the message shows **Held for approval
    in the session** when the reminder or the transcript warning arrives, and **Delivered** if it is
    released.
  - **Desktop:** "This session skips permission prompts. Claude Desktop holds messages from other
    sessions and can't ask you about them, so this message will likely expire unseen. Type in the
    session instead." After the timeout the message shows **Not delivered**, "held by the session".
- **Answer (2026-12-03):** the warning is deferred, not part of M3: messages to sessions that skip
  permission prompts are a niche case to leave for now. RPL-4 ships no bypass warning and no held
  state. The rule stands as a constraint from now on, since it costs nothing: Nakama never declares
  a permission class, never sends an auth line or the token, and never uses the peer path to ask
  for a permission change.
- **RPL-P5 (2026-12-06):** the rule loses nothing. A message posted with the token, as agent-deck
  frames it, or from the session's own child process still arrives as "Another Claude session sent
  a message", and the agent refuses it as the user's answer
  ([RPL-P5](probes/RPL-P5-reply-as-user.md)). Replying as the user is Q90.
- **Affects:** RPL-4 (the rule; no warning in M3), PRD 09 FR-9 and FR-12.

### Q86 · The held-message reminder

- **Spec:** `Notification` (`permission_prompt`) maps to `attention.requested` (permission), as a
  reminder that joins the newest wait of its prompt, or opens one when there is none (Q4, HKH-3).
- **Issue:** a terminal session that holds a peer message (Q85) fires `Notification`
  (`permission_prompt`) about 6 s later, with `message` "A message from another session needs your
  approval" and no `PermissionRequest` ([RPL-P2](probes/RPL-P2-bypass-messages.md)). Today it opens
  a permission wait with no tool. RPL-2 would offer Allow and Deny on it, which can do nothing: no
  helper holds a request. In a session that also has a permission prompt open, it would join that
  wait and keep it open. A tool permission's reminder says "Claude needs your permission"
  (terminal) or "Claude needs your permission to use <tool>" (Desktop).
- **Options:**
  1. Leave it: the session does need the user, and Claude Code's message says why.
  2. Tell it apart by its `message`: a held-message reminder opens its own kind of wait ("A message
     from another session needs your approval in the session"), with no Allow or Deny and never
     joined to a permission wait, and RPL-4 marks the sent message as held.
- **Proposal:** option 2, matching the message text exactly, with today's behavior for any other
  text. The text may change between versions; the launch check (Q51) can flag it.
- **Answer (2026-12-03):** yes, show it: option 2 for the reminder itself. A `Notification`
  (`permission_prompt`) whose `message` is exactly "A message from another session needs your
  approval" opens a wait of its own kind, never joined to a permission wait, and any other text
  keeps today's behavior. Its card says "A message from another session needs your approval in the session", with no Allow or Deny, since the approval happens in
  the session itself, and offers Open conversation. It closes on the session's next event, as other
  waits do (Q7). This is not deferred with Q85: the reminder fires whatever Nakama does before
  sending. Marking the sent message itself as held in the composer (RPL-4) stays deferred with
  Q85. Only the terminal fires it; Desktop holds such messages silently (RPL-P2). RPL-2 builds it.
- **Affects:** RPL-2 (the mapping and the card), HKH-3's reminder mapping, the attention schema,
  ING-1, Q54 (such a reminder is no sign of a pending tool call).
