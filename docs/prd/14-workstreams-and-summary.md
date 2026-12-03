# PRD 14: Workstreams and Summary

## Goal

Summary answers "what am I in the middle of?": every workstream (a Linear ticket, a GitHub milestone,
or an inferred project) with its phases, pull requests, CI and review state, the agents working on it
now, and the next step, with the source of every fact visible.

## User stories

- As a developer, I see each ticket I'm carrying with its phases, their PRs and the sessions on them.
- As a developer, I see at a glance which phase waits on me and what the next step is.
- As a developer, I know which facts are synced, which an agent reported, and which are guesses.
- As a developer, I link a session that nothing linked to the right workstream.
- As a developer, I filter by repository.

## Functional requirements

### Model

- **FR-1** A workstream has an id and title, a tracker (Linear, GitHub milestone, or inferred
  project) and its state, repos, phases, and linked sessions.
- **FR-2** A phase has a name, an order, a status (Planned, In progress, In review, Needs you,
  Merged, Done), linked pull requests and linked sessions.
- **FR-3** Every fact records its source: Linear or GitHub (synced), Agent (a session reported it),
  User (you confirmed or linked it), or Inferred (the aggregator's guess).
- **FR-4** Precedence: synced facts win over agent reports, which win over inferences. A user
  confirmation turns an inference into a user fact. A dismissed inference is never proposed again for
  the same item.
- **FR-4a A task container with typed links (V2 preparation).** Storage models the workstream as a
  container with typed links, each with its source (FR-3): container to ticket or milestone, ticket to
  ticket with the relation type (PRD 13 FR-13), container to session, container to pull request, and
  panel to session. A v1 workstream is then a container with one ticket, milestone or inferred
  project, and v1's screens, wording and FR-1 to FR-19 stay as they are. The spec's
  [V2 direction](../spec.md#v2-direction) turns these containers into tasks. Pending Q65, Q69 and
  Q70; until they are answered, nothing in v1 depends on how V2 groups sessions.

### Linking, in order of trust

- **FR-5 Synced:** tickets from Linear and milestones from GitHub (PRD 13) create workstreams; PRs are
  linked to phases by their branch, title or the ticket's links.
- **FR-6 Deterministic links:** a branch name carrying a ticket id (for example
  `alex/abc-123-fix-login` for ticket `ABC-123`) links its session to the workstream with no model
  call. Ticket key patterns come from the Linear teams the user belongs to.
- **FR-7 Agent reports:** `workstream_report` (PRD 12) records which workstream and phase a session is
  on, with its PR, branch or ticket, as an Agent fact.
- **FR-8 Reminder:** a `SessionStart` hook adds one line of context telling sessions the tool exists
  (only when the MCP server is connected). This is the helper's one deliberate stdout output.
- **FR-9 Inference** is left to the aggregator (PRD 15).

### Derived state

- **FR-10** Phase status derives from facts: merged PR gives Merged; open PR under review gives In
  review; a linked session in Needs you gives Needs you; a linked working session or a draft PR gives
  In progress; nothing yet gives Planned; Done for phases without code that the tracker or an agent
  marks done.
- **FR-11** Progress ("1 of 4 phases merged") and the next step: from rules (the earliest phase
  waiting on you, then the earliest blocked PR), or from the aggregator when it has a better one,
  marked as inferred (spec question Q22). The next step is amber when it waits on you.

### Summary screen

- **FR-12** Header with "Aggregator updated <age>" and Refresh (PRD 15; hidden when the aggregator is
  off).
- **FR-13** Aggregator's notes at the top (PRD 15; hidden until then).
- **FR-14** Repo filter chips.
- **FR-15** One card per workstream: id, title, tracker and state, repos, progress, a phase track, and
  a phase table (phase, status, pull request with CI and review state, agents on it now, source;
  inferred sources in italics), ending with the next step.
- **FR-16** "Not linked to a workstream": live sessions with no workstream, each with a Link action
  that creates a user fact.
- **FR-17** A legend explains sources: synced, Agent, and italic inferred entries.
- **FR-18** Confirm and dismiss actions on inferred facts. Not in the design yet; a design task adds
  them.

### Home strip

- **FR-19** Home's summary strip (PRD 07, FR-4): one compact card per active workstream.

## Acceptance criteria

- **AC-1** Precedence tests: an inference replaced by an agent report, then by a synced fact; a
  confirmed inference survives a re-run; a dismissed one is never re-proposed.
- **AC-2** Branch-name linking tests over a table of branch names and ticket keys, including
  non-matches.
- **AC-3** Phase status and next-step rules produce the expected output for fixture workstreams.
- **AC-4** A `workstream_report` call links the session and shows "Agent" as the source.
- **AC-5** The `SessionStart` context line is emitted only when the MCP integration is connected, and
  is one line.
- **AC-6** Linking an unlinked session from Summary moves it into the workstream with source "User".
- **AC-7** With the aggregator off, Summary shows only synced, agent and user facts and no aggregator
  controls.

## Out of scope

- Running the aggregator (PRD 15); fetching from GitHub and Linear (PRD 13).
- Editing tickets or PRs from Nakama.

## Dependencies

- PRD 13 (synced facts), PRD 12 (`workstream_report`), PRD 03 (sessions), PRD 06, PRD 07.

## Untested assumptions it depends on

- **GitHub, Linear and git** (through PRD 13).

## Open questions

- Q22 (next step source and the Linear phase format).
- V2, not blocking: Q65 (next step without phases), Q69 (milestone and inferred workstreams as
  tasks), Q70 (blocks relations).

## Design references

Design canvas: Summary (dark and light); Home summary strip.
