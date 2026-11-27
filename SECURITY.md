# Security policy

## About this project

Nakama is a personal project, built out of interest and as a way to learn. It is maintained in spare
time, with no company, team or support arrangement behind it.

Every security report will be read and taken seriously. There is, however, **no service-level
agreement**: no promised response time, fix time, disclosure timeline or support window, now or in
the future.

## What Nakama is, and is not, built to resist

Nakama runs only on your own Mac, for one user. By design it has:

- **No network listener.** It accepts input only on a Unix domain socket in its own support
  directory, readable and writable by your user alone. There is no TCP port, so web pages and other
  machines cannot reach it.
- **No server, account or cloud component.** Nothing is sent anywhere except requests to the GitHub
  and Linear APIs (and the Claude Code run of the optional aggregator).
- **No telemetry.**

Because of that, Nakama is not designed or hardened for remote, multi-user or networked threats, and
it does not try to defend against software already running as your user, which can read the same
files and edit the same configs Nakama does.

## What is worth reporting

Reports are most useful where Nakama could cause harm on the machine it runs on, for example:

- A way for a web page or another user account to send events to Nakama, read its data, or trigger
  a reply to an agent.
- Agent-supplied content (panels, messages, titles) rendering as HTML, running script, or becoming a
  control in the UI.
- The installer damaging or leaking another tool's configuration, or leaving a hook behind that
  breaks agent sessions after Nakama is removed.
- The hook helper forwarding data it is meant to strip (tool output, file diffs, full prompts).
- The Linear API key stored outside the macOS Keychain.

## How to report

Use GitHub's private vulnerability reporting on this repository (the Security tab, then "Report a
vulnerability"). Please do not open a public issue for a security problem.

Describe what you found, how to reproduce it, and the impact you expect.

## Supported versions

Only the latest commit on `main` (and, once releases exist, the latest release) gets fixes.
