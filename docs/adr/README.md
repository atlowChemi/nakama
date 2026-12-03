# Architecture decision records

Decisions the spec leaves open are recorded here, one file per decision, numbered in order
(`0001-ui-framework.md`). Each comes from a `kind:decision` issue and needs the maintainer's
approval before it is merged. The spec's own technical decisions are settled and are not revisited
here; problems with them go in [../spec-questions.md](../spec-questions.md).

## Template

```markdown
# <number>. <decision>

- **Status:** proposed | accepted | superseded by <number>
- **Issue:** #<issue>

## Context

What needs deciding and the constraints from the spec and PRDs.

## Options

Each option with its tradeoffs.

## Decision

The choice and the main reason.

## Consequences

What this makes easier or harder, and what follows from it.
```

## Expected decisions

| Issue  | Decision                                                                                 |
| ------ | ---------------------------------------------------------------------------------------- |
| FND-D1 | UI framework: [0001](0001-ui-framework.md), Vue 3 (accepted)                             |
| —      | UI package: [0002](0002-ui-package.md), `@nakama/ui` from source                         |
| CNV-D1 | Markdown rendering: [0003](0003-markdown-rendering.md), markdown-it and Shiki (accepted) |
| SYN-D1 | GitHub access and git reading                                                            |
| DOC-D1 | Docs site generator                                                                      |
