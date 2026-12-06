# Plan 08: Conversation view

PRD: [08 Conversation view](../prd/08-conversation-view.md)\
Milestone: [08 Conversation view](https://github.com/atlowChemi/nakama/milestone/8)

### CNV-P1 · Probe: transcript line types

- **Issue:** [#50](https://github.com/atlowChemi/nakama/issues/50)
- **Kind:** probe
- **Stage:** M3
- **Blocked by:** none
- **Build:** Sample real transcripts from CLI and Desktop sessions (including tool calls, errors,
  compaction, sub-agents, messages from other sessions, and a session that answered a question).
  Catalogue every line type and field the view needs, and where Desktop differs from the CLI. Also
  note the usage fields per assistant message (for USG-5).
- **Touches:** `docs/probes/CNV-P1-transcripts.md`, sanitized fixtures
- **Tests:** Sanitized fixtures committed for CNV-1.
- **Done when:** The write-up lists the line types to support and the fixtures exist.
- **Result (2026-12-03):** [CNV-P1](../probes/CNV-P1-transcripts.md) lists the line types, the
  fields that say who wrote a prompt and who decided a tool call, and where Desktop differs. Fixtures
  in `docs/probes/fixtures/cnv-p1/`.

### CNV-D1 · Decision: markdown rendering

- **Issue:** [#51](https://github.com/atlowChemi/nakama/issues/51)
- **Kind:** decision
- **Stage:** M3
- **Blocked by:** FND-D1
- **Build:** ADR choosing between a UI-side CommonMark parser with an allowlist sanitizer and a
  Rust-side AST sent as structured nodes (PRD 08 open option), covering panel markdown too.
- **Touches:** `docs/adr/0003-markdown-rendering.md`
- **Tests:** None (decision record).
- **Done when:** The maintainer has approved the ADR.

### CNV-1 · Transcript parser and tail reader

- **Issue:** [#52](https://github.com/atlowChemi/nakama/issues/52)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-P1
- **Build:** One module in `nakama-core` that parses transcript lines into conversation items,
  skipping and counting unknown types; an incremental reader that tails a file while a conversation is
  open; a typed command and event stream for the UI. Nothing is stored. The stream's items are
  independent of the transcript format, so another producer can feed the same view later (PRD 08
  FR-8a).
- **Touches:** `crates/nakama-core/src/transcript/**`
- **Tests:** Fixture parse tests for CLI and Desktop; unknown line skipped; appended lines streamed;
  50,000-line parse time; database scan finds no transcript text.
- **Done when:** PRD 08 AC-1, AC-2, AC-6 and the parse-time part of AC-3 pass.
- **Note (CNV-P1):** parse the kinds in CNV-P1's answer table and skip the rest by kind. A prompt's
  author is `origin.kind` (`human`, `peer`, `task-notification`); a message that arrived mid-turn is
  an `attachment` of type `queued_command`, not a `user` line. One API response is written as one
  line per content block, each repeating its `usage`: count usage once per `message.id` (USG-5).
  Never copy `session-owner` lines or the `credential_org` attachment into items, logs or errors.

### CNV-2 · Agents session list

- **Issue:** [#53](https://github.com/atlowChemi/nakama/issues/53)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** SHL-2, ING-4
- **Build:** The Agents screen's list: filter chips with counts, live count, rows as designed,
  selection reflected in the route.
- **Touches:** `apps/desktop/src/screens/agents/list*`
- **Tests:** Chip counts and filtering on fixtures; selection by route.
- **Done when:** PRD 08 AC-5 passes.

### CNV-3 · Conversation rendering

- **Issue:** [#54](https://github.com/atlowChemi/nakama/issues/54)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-1, CNV-2, CNV-D1
- **Build:** Prompts, sanitized assistant markdown, collapsed tool calls that expand to output, live
  tail that follows the bottom unless scrolled up, virtualization, and the missing-transcript state.
  The components take conversation items, not transcript lines or file paths (PRD 08 FR-8a).
  Markdown and code follow [ADR 0003](../adr/0003-markdown-rendering.md) (accepted): markdown-it
  tokens rendered into our own components in `packages/ui`, with no `v-html`, the link allowlist,
  the navigation guard and images not loaded; Shiki core with the JavaScript regex engine and the
  CSS-variables theme mapped to the design tokens, loaded on first use, highlighting each code block
  once it is complete, cached by language and code. Add exactly the packages and versions the ADR
  lists as approved.
- **Decided during CNV-P1 (2026-12-03):**
  - A `task-notification` turn (a background sub-agent or shell command finished) shows as a
    collapsible result, not a user message. It is labelled with the launching call's description,
    found by the notification's `tool-use-id`, or "Background task" when no call matches.
  - A message Nakama sent shows as the user's own message with a small "Sent from Nakama" mark,
    without Claude Code's wrapper or its peer paragraph. RPL-4 matches it by what Nakama recorded
    sending (text, time, target session) against the peer line's raw text.
  - Any other message from another session shows as a "Message from another session" card,
    labelled with the sender's name (`origin.name`) when there is one.
  - Thinking and the compaction summary are collapsed. Desktop's `update_plan` and `wrap_up` calls
    are not shown as tool calls. An `AskUserQuestion` answered `"[No preference]"` reads "Skipped".
    A tool call Nakama allowed or denied says so (`permissionDecision.source: "hook"`).
- **Touches:** `apps/desktop/src/screens/agents/conversation*`, `packages/ui/src/markdown/**`
- **Tests:** Rendering order on fixtures; HTML and script in a message render as text; the ADR's
  hostile link and image fixtures; expand and collapse by keyboard; scroll-follow behaviour; code
  blocks highlight only when complete, and once.
- **Done when:** PRD 08 AC-3 and AC-4 pass.

### CNV-4 · Header and details rail

- **Issue:** [#55](https://github.com/atlowChemi/nakama/issues/55)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-2, HKH-4
- **Build:** Header (title, project, launcher, mode, status pill) and rail (state, launcher,
  directory, mode and effort, process and liveness, start time, plan with progress, usage slot,
  Reveal transcript in Finder).
- **Touches:** `apps/desktop/src/screens/agents/details*`, a reveal command
- **Tests:** Rail fields from a fixture session; plan progress rendering; reveal command test.
- **Done when:** PRD 08 AC-7 passes and the rail matches the design (usage filled by USG-6).
- **Note (CNV-P1):** plan progress comes from Desktop's `mcp__ccd_turn__update_plan` calls.
  Terminal sessions in Claude Code 2.1.332 have no todo or task tool, so their rail shows no plan.

### CNV-5 · Inline pending attention

- **Issue:** [#56](https://github.com/atlowChemi/nakama/issues/56)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-3, HKH-3
- **Build:** The pending question or permission at the end of the conversation ("Claude is asking"),
  with its actions disabled until RPL-2 and RPL-5.
- **Touches:** `apps/desktop/src/screens/agents/conversation*`
- **Tests:** Appears and resolves with attention events.
- **Done when:** A pending attention shows inline in the conversation.

### CNV-6 · Unread in Agents

- **Issue:** [#137](https://github.com/atlowChemi/nakama/issues/137)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** ING-8, CNV-2, SHL-D2
- **Build:** The Unread filter chip and count, unread row marking, marking seen on open, "Mark as
  read", and tool labels on rows and the header.
- **Touches:** `apps/desktop/src/screens/agents/**`
- **Tests:** Opening a conversation clears Unread; Mark as read clears it; chip counts match.
- **Done when:** PRD 08 FR-2a is met.

### CNV-7 · Conversation-first layout and command highlighting

- **Issue:** [#262](https://github.com/atlowChemi/nakama/issues/262)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-5, RPL-4
- **Build:** The conversation as the main thing on the Agents screen: full height under a one-line
  header (list toggle, title, project, launcher, mode, status pill, details toggle); its messages,
  waits and composer in a centred column about 760 points wide, the composer pinned at the bottom.
  The session list (264 points, down to 240) hides beside an open conversation, from its toggle or
  ⌃⌘S. The details rail (300 points) is a column beside the conversation on a wide main area and a
  panel over it on a narrow one (under 1,080 points), never under it. Nakama remembers the list and
  the wide rail; over the conversation the rail starts closed. Shell commands are highlighted with
  the existing Shiki setup in tool-call rows, Home's permission cards and the popover's rows; tool
  output stays plain. Follow-up: an expanded tool call that is not a command shows its input as
  pretty-printed, highlighted JSON, and a result that is a whole JSON object or array (not cut
  short, at most 20,000 characters) is pretty-printed and highlighted too.
- **Touches:** `apps/desktop/src/screens/agents/AgentsScreen.vue`, `ConversationHeader.vue`,
  `ConversationView.vue`, `useAgentsLayout.ts`; `packages/ui` `PanelToggle`, `CodeBlock`,
  `CodeLine`, `ToolCallRow`, `VirtualFeed`, `markdown/highlight.ts`
- **Tests:** Stories at 1,000 and 1,440 points with the list and the rail open and closed; the rail
  never under the conversation; the remembered panels; ⌃⌘S and focus when a panel closes;
  highlighted commands in ToolCallRow, NeedsCard and the popover, with output and paths plain.
- **Done when:** The layout matches the "Agents · conversation first" board in dark and light.

### CNV-8 · Images in the conversation

- **Issue:** [#264](https://github.com/atlowChemi/nakama/issues/264)
- **Kind:** task
- **Stage:** M3
- **Blocked by:** CNV-3
- **Build:** A prompt's pasted images, and the images a tool returned, shown as thumbnails that open
  a larger view (Escape closes it). Items carry where each image is in the transcript (line,
  block, type, size, dimensions), never its data; a `conversation_image` command reads one image
  when it shows, for the main window only, and refuses anything but PNG, JPEG, GIF or WebP as
  base64 up to 10 MB, whose first bytes are its declared type's and whose header says at most
  8,000 px a side and 40 megapixels. Images render from `data:` URLs, which the CSP already
  allows; nothing is loaded from the network, and ADR 0003's rule that markdown images are not
  loaded stays.
- **Touches:** `nakama-schema` (transcript items), `crates/nakama-core/src/transcript/**`,
  `apps/desktop/src-tauri/src/conversation*`, `apps/desktop/src/screens/agents/ConversationItem.vue`,
  `ConversationView.vue` (the one viewer) and the image composable,
  `packages/ui/src/conversation/ImageTiles.vue` and `ImageViewer.vue`
- **Tests:** Parser places for prompt and tool-result images; a hostile media type and an
  oversized image carry no place and are refused when read; a made-up or stale place reads
  nothing; the command only for the main window; data URLs only for the four types and plain
  base64; stories for every tile state and the larger view, opened and closed by keyboard.
- **Done when:** A pasted image can be seen in the conversation, as a thumbnail and larger on
  click.
