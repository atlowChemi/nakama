# PRD 15: Aggregator

## Goal

A headless Claude Code run fills the gaps the deterministic sources leave in Summary (unlinked
sessions, phases a ticket does not list, cross-cutting observations) and never overrides them. It
spends the user's own subscription, so it runs rarely, within explicit limits, and can be turned off.

## User stories

- As a developer, sessions nothing else could link are linked to the right workstream, marked as
  inferred until I confirm.
- As a developer, I read short notes that connect things across sessions that I would otherwise hold
  in my head.
- As a developer, the aggregator never eats my limits: it skips runs when my 5-hour window is high,
  and I can see what it costs or turn it off.

## Functional requirements

### What it does

- **FR-1** Links sessions that nothing else linked to a workstream and phase.
- **FR-2** Proposes phases a ticket does not list, taken from session plans.
- **FR-3** Writes the Aggregator's notes: short cross-cutting observations, each tagged with its
  workstream or "Across".

### How it runs

- **FR-4 Triggers:** after `turn.finished` events, debounced (at most once every few minutes), and the
  manual Refresh. Never on a timer while nothing changes.
- **FR-5 Own events excluded:** the aggregator's own Claude Code run also fires hooks. Its session is
  recognized and labelled as the aggregator, hidden from Home and Agents, never counted in Needs you,
  and its events never trigger another run.
- **FR-6 Input:** a compact digest built by the backend: changed sessions' previews and plans,
  branches, the current workstream model, and recent GitHub and Linear changes. Never raw transcripts
  or tool output. The digest has a size cap.
- **FR-7 Output:** structured results written through MCP tools, every item marked inferred. The
  spec's tool list has no tool for notes or proposals (spec question Q11); this PRD adds
  aggregator-only tools that ordinary sessions cannot call.
- **FR-8 Model:** a small, fast model by default, configurable in Settings.

### Trust rules

- **FR-9** Inferred items render in italics with the label Inferred; a synced fact or an agent report
  replaces them; confirm makes them user facts; dismiss stops them being proposed again (PRD 14,
  FR-4).

### Cost limits

- **FR-10** Runs are capped per hour (configurable).
- **FR-11** Runs are skipped while the Claude 5-hour window is above a threshold (default 80%), and
  when the window is unknown, the run is skipped too, conservatively.
- **FR-12** Its consumption is shown on the Usage screen like any other session (PRD 10, FR-15).
- **FR-13** It can be turned off entirely; Summary then shows only synced facts, agent reports and
  user facts.
- **FR-14** "Aggregator updated <age>" and the reason for the last skip or failure are visible on
  Summary.

## Acceptance criteria

- **AC-1** The digest for a fixture state contains no transcript text or tool output and stays under
  its size cap with 50 active sessions.
- **AC-2** Ten `turn.finished` events within the debounce window cause one run; the aggregator's own
  `turn.finished` causes none.
- **AC-3** With the 5-hour window at 85% (or unknown), a trigger is skipped and the reason is shown.
- **AC-4** The hourly cap holds under a burst of triggers (fake clock test).
- **AC-5** Every item the aggregator writes is stored with source Inferred, and an ordinary session
  calling an aggregator-only tool is refused.
- **AC-6** Turning the aggregator off stops all runs and hides its notes and controls.
- **AC-7** The aggregator's session never appears on Home, in Agents, or in the menu bar count, and
  does appear on the Usage screen.

## Out of scope

- Any action outside Nakama (editing tickets, commenting on PRs).
- Reading raw transcripts.

## Dependencies

- PRD 14 (workstream model and trust rules), PRD 12 (MCP server), PRD 10 (5-hour window, usage
  listing), PRD 03.

## Untested assumptions it depends on

- **Usage limits** (through PRD 10): the threshold needs a live 5-hour window.
- Not in the spec's list: a headless Claude Code run with a restricted MCP configuration and a chosen
  model behaves as needed. A short probe precedes the runner.

## Open questions

- Q11 (aggregator output tools), Q12 (the aggregator observing itself; the `SessionStart` line's cost
  in every session).

## Design references

Design canvas: Summary (Aggregator's notes, Refresh, inferred sources).
