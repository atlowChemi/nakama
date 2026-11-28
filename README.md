# Nakama

**Every AI coding session you run, in one place you can act from.**

Nakama is a local macOS app that tracks your AI coding agent sessions: which ones are blocked on you,
what each one is doing and said, and what all of them add up to across tickets, pull requests and
repos. It observes sessions wherever they were started (a terminal, an IDE, Claude Code inside the
Claude Desktop app, OpenCode) instead of only the ones it launched itself.

> **Status: planning.** There is no application code yet. This repository currently holds the
> product requirements and the implementation plan. See [docs/plans/README.md](docs/plans/README.md)
> for the build order, and the [Nakama v1 project](https://github.com/users/atlowChemi/projects/2) for live progress.

Nakama is a personal project, built out of interest and for learning. It runs only on your own
machine, and comes with no support commitment or service-level agreement of any kind.

## The name

In Japanese, 仲間 (_nakama_) means your companions: the crew you go through things with. Read in
Hebrew, נקמה (_nekama_) means revenge. Nakama is both: your crew of agents, and your revenge on the
overhead of herding it. Your agents are your nakama.

## What it will do

- **Never miss a blocked agent.** A session waiting on a permission or a question shows up within
  seconds, with a native notification and a count in the menu bar.
- **Act without switching windows.** Allow or deny a tool call, answer a question, or message a
  session from Nakama.
- **See the whole picture.** Read any session's conversation, and see workstreams (tickets, phases,
  pull requests) across all agents and repos.
- **Know your budget.** Live subscription limits for Claude and Codex, and what the same usage would
  cost on the API.
- **Feel the progress.** Personal stats on commits, pull requests and reviews, compared only with
  your own past.

## Principles

- **Zero manual setup.** Install the app and click Connect. Nakama shows every config change before
  writing it, and can undo it.
- **Observe, never own.** Nakama never launches or wraps agents, and must never slow down or break a
  session, even when Nakama is not running.
- **Local and private.** Everything stays on your Mac. No account, no server, no telemetry.
- **Facts over guesses.** Data from a real source (GitHub, Linear, the agent itself) wins over
  inference, and inferred data is always marked as such.
- **Honest about limits.** Where Nakama cannot do something exactly, the UI says so.

## Supported sources (v1)

| Source                              | Session status | Conversation | Reply | Usage limits |
| ----------------------------------- | -------------- | ------------ | ----- | ------------ |
| Claude Code CLI (any terminal, IDE) | Yes            | Yes          | Yes   | Yes          |
| Claude Code in Claude Desktop       | Yes            | Yes          | Yes   | Yes          |
| OpenCode                            | Yes            | Yes          | Yes   | No           |
| Codex                               | Not in v1      | Not in v1    | No    | Yes          |

GitHub, Linear and local git history are not session sources: they feed workstreams and Stats.

## How it works

```mermaid
flowchart TB
  CC["Claude Code (CLI and Desktop)"] -->|hooks| H["nakama helper"]
  OC["OpenCode"] --> P["OpenCode plugin"]
  H -->|Unix socket| S
  P -->|Unix socket| S
  CX["Codex rollout logs"] --> W["Codex watcher"]
  GH["GitHub, Linear, local git"] --> Y["Sync"]
  subgraph APP["Nakama.app (Tauri, Rust backend)"]
    S["Socket server (validates every message)"] --> C["Core: status reducer, liveness, transcripts, workstreams"]
    W --> C
    Y --> C
    C --> DB[("SQLite")]
    C --> UI["Webview UI"]
    C --> MB["Menu bar and notifications"]
  end
  S -. "permission decisions, messages" .-> H
```

- A small helper binary runs as a Claude Code hook, keeps only the fields Nakama needs, and forwards
  them over a user-only Unix socket. It exits immediately when Nakama is not running.
- The Rust backend validates every message against a JSON Schema generated from its own types,
  stores events in SQLite, and derives each session's status with a pure reducer.
- Transcripts are read in place, on demand. Nakama never copies conversations into its database.

## Repository layout

```
docs/
  prd/               Product requirement documents, one per capability
  plans/             Implementation plans, one per PRD, plus the overall order
  probes/            Results of short experiments that test unverified assumptions
  adr/               Architecture decision records
  spec.md            The product specification
  spec-questions.md  Open questions about the spec, for the maintainer
  prior-art.md       Related projects and what Nakama learned from them
```

Application code (a pnpm and Cargo workspace with the Tauri app, the schema crate, the helper, the
OpenCode plugin and the docs site) arrives with the first milestone; the proposed layout is in
[docs/prd/01-foundation.md](docs/prd/01-foundation.md).

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: it explains the tooling,
how a plan task becomes a pull request, and how to raise a problem with the spec.

Security issues: see [SECURITY.md](SECURITY.md), which also explains what Nakama's local-only
design does and does not defend against. Please do not open public issues for them.

## License

[MIT](LICENSE)
