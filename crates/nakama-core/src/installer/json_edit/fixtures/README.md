# Installer corpus (PRD 05 AC-1)

Config files for the format-preserving JSON editor (INS-1). Every byte matters: the formatter,
editorconfig and Git's line-ending conversion are switched off for this folder. Files from the
owner's machine (`real-shape.json`) are sanitized structural shapes: key names and nesting, layout
and key order, with values and user-data keys replaced by placeholders (strings `"<string>"`,
numbers `0`, booleans `false`). See [INS-P1](../../../../../../docs/probes/INS-P1-config-merge.md).

These files are for the editor, not for Claude Code: the placeholders are not valid settings, and
Claude Code run against them skips its hooks and runs its config migrations (INS-P1, Run 5).

Unless a file is listed under "Special cases", the expectation is: Connect then Disconnect gives
back the original bytes, and Connect twice equals Connect once.

## `settings/` (`~/.claude/settings.json`)

| File                                 | What it tests                                                                                  |
| ------------------------------------ | ---------------------------------------------------------------------------------------------- |
| `real-shape.json`                    | The owner's file: 13 hook events with empty arrays written over two lines, a status line, plugins, no final newline |
| `empty-object.json`                  | `{}` with a final newline                                                                      |
| `empty-object-no-final-newline.json` | `{}` alone                                                                                     |
| `no-hooks.json`                      | Other settings, no `hooks` key                                                                 |
| `user-hooks.json`                    | The user's own hooks on the same events (matchers, timeouts, several groups) and a status line with quotes, pipes and `$PWD` |
| `tabs-crlf.json`                     | Tab indentation and CRLF line endings                                                          |
| `four-spaces.json`                   | Four-space indentation                                                                         |
| `compact.json`                       | Everything on one line                                                                         |
| `inline-arrays.json`                 | Arrays and objects written inline, `[]` and `[ ]`                                              |
| `escapes-and-unicode.json`           | `\u` escapes, `\/` and raw non-ASCII in the status line command (its raw literal must come back) |

## `claude-json/` (`~/.claude.json`)

Claude Code writes this file as `JSON.stringify(config, null, 2)`: two spaces, raw non-ASCII, inline
`{}` and `[]`, no final newline. It rewrites the file often and reorders its top-level keys when it
does.

| File                    | What it tests                                                             |
| ----------------------- | ------------------------------------------------------------------------- |
| `real-shape.json`       | The owner's file, trimmed: top-level keys, project entries, one MCP server |
| `no-mcpservers.json`    | No `mcpServers` key                                                       |
| `empty-mcpservers.json` | `"mcpServers": {}`                                                        |
| `non-ascii.json`        | Raw non-ASCII values                                                      |

## Special cases

| File                                 | Expectation                                                                                   |
| ------------------------------------ | --------------------------------------------------------------------------------------------- |
| `settings/stale-nakama-path.json`    | Holds a Nakama entry pointing at an old home. Connect replaces it; Disconnect leaves no Nakama entry, so the result is not the original |
| `settings/mixed-group.json`          | A Nakama handler hand-merged into the user's own group. Connect adds nothing for that event; Disconnect removes only that handler and keeps the user's |
| `claude-json/nakama-name-taken.json` | An MCP server named `nakama` that is not Nakama's. Connect refuses and writes nothing          |
