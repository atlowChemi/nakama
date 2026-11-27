# Probes

A probe is a short experiment that tests an assumption before the feature that depends on it is
built. Each probe is a `kind:probe` issue and ends in one write-up here, named after its task id
(`ING-P1-desktop-liveness.md`).

Throwaway scripts used by a probe go in `scripts/`. Fixtures taken from real sessions must be
stripped of prompts, file paths, repository names and anything private before they are committed.

## Write-up template

```markdown
# <ID>: <question>

- **Date and versions:** macOS, Claude Code, Claude Desktop, OpenCode or Codex versions
- **Question:** the assumption being tested, quoted from the plan
- **Setup:** what was run, where, and how
- **Observations:** what happened, with sanitized logs or payloads
- **Answer:** yes, no, or partly, in one paragraph
- **Consequences:** what changes in which PRD or plan task (and the PR that changes it)
```
