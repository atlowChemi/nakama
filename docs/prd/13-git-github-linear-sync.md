# PRD 13: Git, GitHub and Linear sync

## Goal

Nakama keeps an up-to-date, authoritative picture of your commits, pull requests, CI, reviews and
tickets, from local git history, GitHub (through your `gh` login) and Linear (through an API key in
the Keychain). Workstreams (PRD 14) and Stats (PRD 16) build on it; neither talks to these sources
directly.

## User stories

- As a developer, Nakama knows my pull requests, their CI and review state, and my reviews, without a
  separate GitHub login.
- As a developer, my local commits count, including private repos and unpushed work, and agent
  co-authors are recognized from `Co-Authored-By` trailers.
- As a Linear user, I paste an API key once; Nakama stores it in the Keychain and reads my assigned
  tickets.
- As a developer, synced facts never go stale silently, and syncing never slows the app.

## Functional requirements

### Repositories and identity

- **FR-1** Repositories are discovered from session working directories (their git roots) and can be
  added or removed in Settings.
- **FR-2** "You" are identified by the GitHub login from `gh` and by your git author emails (from git
  config, plus any added in Settings).

### Local git

- **FR-3** Commits per repo (author, time, branch where known) are read from local history, including
  unpushed work.
- **FR-4** `Co-Authored-By` trailers are parsed; co-authors are classified as agent (a known list:
  Claude, Codex and others, by email or name, extendable in Settings) or pairing (people).

### GitHub

- **FR-5** Through the user's `gh` authentication: your pull requests (state, title, repo, branch,
  created, merged, closed), CI status, reviews and approvals received, and approvals you gave.
- **FR-6** Polling at most every few minutes, with backoff on errors and respect for GitHub's rate
  limits; a manual refresh exists.

### Linear

- **FR-7** An API key entered in Settings is stored in the macOS Keychain and never written elsewhere.
- **FR-8** Tickets assigned to you: identifier, title, state, team, and phases listed in the
  description (format: spec question Q22).
- **FR-9** Polling at most every few minutes, with backoff.

### Facts

- **FR-10** Every synced fact is stored with its source (GitHub, Linear or Git) and sync time, and is
  the authoritative value for what it covers.
- **FR-11** Sync status per source (last success, last error) is shown in Settings and next to the
  numbers that depend on it.
- **FR-12** No network access except to the GitHub and Linear APIs.

### Ticket relations (V2 preparation)

- **FR-13** Sync stores, for the tickets and pull requests it already fetches, their relations even
  though v1's screens do not use them: parent and sub-issue (Linear and GitHub), blocks and blocked
  by, related and duplicate, and the issues a pull request closes or references. Each relation keeps
  its type, its source and its sync time, like any synced fact (FR-10). The spec's
  [V2 direction](../spec.md#v2-direction) groups sessions into tasks from them (Q70). No extra
  requests beyond what one sync of those items needs, and no new hosts. So for now only the related
  ticket's id is stored: a parent or a blocking ticket that is not assigned to the user is not
  fetched, although V2 needs the top-most active parent. Whether and how to fetch it is part of
  Q70.

## Acceptance criteria

- **AC-1** Trailer parsing tests cover multiple trailers, mixed case, agent and human co-authors, and
  malformed lines.
- **AC-2** Against a fixture repository, commit counts per day and per repo match `git log` output.
- **AC-3** GitHub sync against recorded API responses produces the expected PRs, CI states, reviews
  and approvals; a rate-limit response causes backoff, not repeated calls.
- **AC-4** The Linear key is retrievable only from the Keychain; the SQLite file and logs never
  contain it (test scans for the fixture key).
- **AC-5** With the network off, the app keeps working and shows the last sync time per source.
- **AC-6** A network capture during a sync shows connections only to GitHub and Linear API hosts.
- **AC-7** Against recorded responses, sync stores each relation of FR-13 with its type and source.

## Out of scope

- Workstream linking and phases (PRD 14); stats computation (PRD 16).
- GitHub Enterprise and self-hosted Linear (later, if asked for).

## Dependencies

- PRD 03 (storage, session working directories), PRD 05 (Settings), PRD 06 (shell).

## Untested assumptions it depends on

- **GitHub, Linear and git:** sync for workstreams and Stats, including `Co-Authored-By` parsing.

## Open options

- **GitHub access:** call `gh api` as a subprocess (no token handling in Nakama at all; slower, one
  process per call) or read the token once with `gh auth token` and use an HTTP client (faster, one
  connection; Nakama holds the token in memory). The first fits "reuse `gh` authentication" most
  literally.
- **Git reading:** a Rust git library (no subprocess, but a native dependency) or the `git` CLI (always
  matches the user's git, simple to test against `git log`).

## Open questions

- Q19 (which identities and agents count), Q22 (Linear phase format).
- V2, not blocking: Q70 (what "actively worked on" means for blocks relations); FR-13 only stores
  what any answer needs.
