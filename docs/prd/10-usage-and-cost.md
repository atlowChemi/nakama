# PRD 10: Usage and cost

## Goal

You know your budget: live subscription limits for Claude and Codex, how fast you are using them,
and what the same tokens would cost at API list prices, with every number showing where it came from
and how fresh it is.

## User stories

- As a developer, I see my Claude 5-hour and weekly windows and my Codex windows: how much is used and
  when each resets.
- As a developer, I am warned in plain words when I am using a window faster than it allows.
- As a developer, I see what my usage would cost on the API, by day, provider, model and project, to
  judge whether my plan pays off.
- As a developer, I see one session's tokens and cost in its details rail.
- As a developer, I am never shown a stale number as if it were current.

## Functional requirements

### Claude limits

- **FR-1** A status line forwarder (`nakama statusline`) receives Claude Code's status line payload,
  sends a usage snapshot with its `rate_limits` to Nakama, then runs the user's original status line
  command with the same input and prints its output, so nothing visible changes. With no original
  command, it prints nothing.
- **FR-2** It is fast and fail-safe like the hook helper: Nakama down or slow never delays or changes
  the status line output.
- **FR-3** An installer target (PRD 05) wraps the existing status line command, as in the design
  (`nakama-statusline <original command>`), and Disconnect restores the original exactly. It shows in
  the "Connect Claude Code" review alongside the hooks.

### Codex limits

- **FR-4** A watcher follows `~/.codex/sessions/**/rollout-*.jsonl` with file system events (no
  polling), reads only `token_count` events, and takes their `rate_limits`.
- **FR-5** Windows are classified by their duration, since Codex does not keep them in fixed slots.

### Snapshots

- **FR-6** Usage snapshot types (provider, source, observed time, windows labelled by duration with
  percent used and reset time) are added to the schema crate; snapshots are stored for 90 days.
- **FR-7** Windows are always labelled by duration ("5-hour window", "Weekly"), never by slot.
- **FR-8** Freshness: each provider shows its source and age ("from statusline · 20s ago"). Past a
  staleness threshold the last value is shown with its age; past a second threshold the window shows
  "unknown".

### Limits on screen

- **FR-9** Each window is a bar with a tick marking how far into the window you are. A bar more than
  a margin ahead of its tick turns amber, with a projection in words ("At this pace you'll reach the
  limit in about 1h 10m, before it resets"); otherwise a calm note ("On pace for about 86% by reset",
  "Comfortably within the window").
- **FR-10** Home's usage card shows the same windows compactly (PRD 07, FR-2).

### API-equivalent cost

- **FR-11** Token counts (input, output, cache read, cache write) per session, model and day are taken
  from Claude transcripts' usage fields and Codex `token_count` events. Only counts are stored, never
  content (see spec question Q1).
- **FR-12** A bundled, versioned price table (API list prices per model) converts tokens to cost. It
  ships with the app; there is no network lookup. Unknown models show tokens with "price unknown".
- **FR-13** Usage screen, for Today, 7 days or 30 days: totals (estimated cost split by provider,
  tokens with cache-read share, sessions and projects, busiest project), a daily chart split by
  provider, a by-model table (input, output, cache read, estimated cost) and a by-project breakdown.
- **FR-14** A note says subscription billing is flat and these figures are estimates at API list
  prices.
- **FR-15** The aggregator's own consumption is listed like any other session (PRD 15).
- **FR-16** The conversation details rail shows the session's tokens and API-equivalent cost (PRD 08,
  FR-10).

## Acceptance criteria

- **AC-1** With an original status line command, the forwarder's output is byte-identical to running
  that command directly with the same input, with Nakama running and with Nakama stopped.
- **AC-2** The forwarder adds under 20 ms to the status line at p95 with Nakama running.
- **AC-3** Connect then Disconnect restores the original `statusLine` entry byte for byte.
- **AC-4** A fixture rollout file appended with `token_count` events updates the Codex windows within
  2 seconds, and windows are labelled by duration.
- **AC-5** With no snapshot for longer than the thresholds, the screen shows the last value with its
  age, then "unknown".
- **AC-6** Projection tests: given percent used, elapsed fraction and reset time, the text and amber
  state match expected outputs for ahead, on-pace and comfortable cases.
- **AC-7** For fixture transcripts with known usage, totals per model and day match hand-computed
  costs to the cent.
- **AC-8** The database contains token counts but no message text after ingesting fixture transcripts.

## Out of scope

- Billing data from provider accounts (Nakama has no account access).
- OpenCode usage limits (none in v1).

## Dependencies

- PRD 02 (schema), PRD 03 (storage), PRD 05 (installer targets), PRD 08 (transcript parser, for
  usage fields), PRD 06 (screen).

## Untested assumptions it depends on

- **Usage limits:** do `rate_limits` reach the status line on the owner's plan in the current Claude
  Code version, and does the forwarder wrap an existing status line command without visible change?
- **Codex:** the `token_count` and `rate_limits` shape in the installed Codex version.

## Open questions

- Q1 (storing token counts derived from transcripts), Q14 (status line coverage for Desktop-only
  users), Q15 (Codex cost data), Q16 (amber used for diff removals and Stats decoration).

## Design references

Design canvas: Usage (dark and light); Home usage card; Connect Claude Code (status line change).
