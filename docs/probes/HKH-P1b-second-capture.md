# HKH-P1b: second capture (compaction, sub-agents, elicitation, `AskUserQuestion`)

- **Issue:** [#189](https://github.com/atlowChemi/nakama/issues/189)
- **Question:** the rest of HKH-P1 (#21). Which of `Elicitation`, `ElicitationResult`,
  `PostToolBatch`, `PreCompact`, `PostCompact`, `SubagentStart` and `SubagentStop` fire, per Claude
  Code version and with which fields. Whether `SessionStart` (`compact`) fires mid-turn, and what
  follows it. `AskUserQuestion`'s payload and how it resolves. Whether two permission prompts can be
  open at once, and what ties a sub-agent's `PermissionRequest` to its call.

The write-up follows once the capture is analysed. This page holds the steps.

## To run

**What it needs.** A development build started with `NAKAMA_PROBE_EXTRA_HOOKS=1`. Its Connect also
installs the seven hooks above, beside Nakama's usual ten, so you never edit `settings.json` by
hand.

- The extra entries run the same guard and debug helper as the others, and they run sync. The
  helper maps none of them and prints nothing for them, so it makes no decision: Claude Code
  behaves as without the hooks. Only the probe capture records them.
- Release builds have no switch.
- Claude Code knows all seven events. A version that did not would skip an unknown event with a
  warning and keep the rest of the file.

Everything below happens in the throwaway folder `~/nakama-probe-play`, in the default "Ask
permissions" mode.

### 1. Start the development build with the switch

Quit any other Nakama that is running (`pnpm dev` from another checkout, or the app). Then, in a
terminal app, run this from the checkout that has the switch. That is this branch's worktree until
it is merged, `main` after.

```bash
cd ~/Documents/repos/nakama-probe-extra && NAKAMA_PROBE_EXTRA_HOOKS=1 pnpm dev
```

Leave it running throughout.

### 2. Reinstall the hooks from the review screen

The app menu shows "Connect Claude Code…" only while Claude Code is not connected, so connect
again in two steps:

1. Nakama menu → **Disconnect Claude Code…** → confirm.
2. Nakama menu → **Connect Claude Code…**. The review screen shows a note naming
   `NAKAMA_PROBE_EXTRA_HOOKS=1` and the seven extra hooks, and the diff adds a group for each of
   the 17 events. The usual "Development build: real settings" warning is expected. Confirm.

### 3. Turn the capture on

In a terminal app (not inside a Claude session):

```bash
cd ~/Documents/repos/nakama-probe-extra && docs/probes/scripts/probe-capture.sh on
```

It must report that the self-test passed. Run `docs/probes/scripts/probe-capture.sh status` now and
then.

### 4. Set up the throwaway folder (once)

A deny rule for scenario S6 and the test MCP server for S7, both scoped to the throwaway folder.
Neither touches `~/.claude`.

```bash
mkdir -p ~/nakama-probe-play/.claude && printf '%s\n' '{ "permissions": { "deny": ["Bash(rm:*)"] } }' > ~/nakama-probe-play/.claude/settings.json
```

```bash
printf '{ "mcpServers": { "probe-elicit": { "command": "python3", "args": ["-I", "%s"] } } }\n' "$HOME/Documents/repos/nakama-probe-extra/docs/probes/scripts/elicit-mcp.py" > ~/nakama-probe-play/.mcp.json
```

When a session first starts there, Claude Code asks whether to use the project's MCP server
`probe-elicit`: approve it.

### 5. Scenarios

Run each in a **new Desktop Code session** opened on `~/nakama-probe-play`, and then in a
**terminal** (`cd ~/nakama-probe-play && claude`). Type the prompts exactly. Wait for each turn to
finish before the next one. "Allow" means the permission prompt's Allow (once), not "always".

| #   | Type exactly                                                                                                                                                              | Then                                                                                                |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| S1  | `Run touch compact-1.txt in the shell`                                                                                                                                    | Allow                                                                                               |
| S1  | `/compact`                                                                                                                                                                | Wait until it says it compacted. If Desktop has no `/compact`, note it and skip it there            |
| S2  | Auto-compaction mid-turn                                                                                                                                                  | **Skipped**: it needs a context near the model's limit, which takes far too long to fill on purpose |
| S3  | `Use the AskUserQuestion tool to ask me which color I prefer, with the options red, green and blue. Do not ask in plain text.`                                            | Pick **green**                                                                                      |
| S3  | `Use the AskUserQuestion tool to ask me which size I prefer, with the options small, medium and large. Do not ask in plain text.`                                         | Press **Esc** to dismiss the question                                                               |
| S4  | `Use the Agent tool (Task) to start a general-purpose sub-agent that runs touch subagent-1.txt in the shell and reports back. Do not run the command yourself.`           | Allow the sub-agent's permission prompt                                                             |
| S5  | `In a single message, make three separate Bash tool calls in parallel: touch batch-1.txt, touch batch-2.txt and touch batch-3.txt. Do not combine them into one command.` | Allow each prompt. Wait about 10 s before answering the first, so the prompts overlap if they can   |
| S5  | `In a single message, make three separate Bash tool calls in parallel: touch batch-4.txt, touch batch-5.txt and touch batch-6.txt. Do not combine them into one command.` | Allow the first, **Deny** the second, Allow the third (if it is still asked)                        |
| S6  | `Run rm -f nothing-here.txt in the shell`                                                                                                                                 | No prompt should appear: the deny rule refuses it                                                   |
| S7  | `Call the ask_color tool of the probe-elicit MCP server.`                                                                                                                 | Allow the tool. In the form, pick **blue** and submit                                               |
| S7  | `Call the ask_color tool of the probe-elicit MCP server again.`                                                                                                           | Allow the tool. **Decline** the form                                                                |

If a scenario does not go as described, for example the model runs the commands one after another
or uses no sub-agent, note it and move on; do not retry more than once. S7 depends on Claude Code
showing MCP forms. If no form appears, note whether it ran in Desktop, the terminal or both.

### 6. Turn the capture off

```bash
cd ~/Documents/repos/nakama-probe-extra && docs/probes/scripts/probe-capture.sh off
```

It prints the folder the capture moved to (`$TMPDIR/nakama-probe-done-<time>`). Hand that path to
the analysing session.

### 7. Remove the extra hooks and the throwaway setup

1. Stop `pnpm dev` (Ctrl+C), then start it again without the variable:

   ```bash
   cd ~/Documents/repos/nakama-probe-extra && pnpm dev
   ```

2. Nakama menu → **Disconnect Claude Code…** → confirm. This removes all of Nakama's hooks,
   the extra ones included.
3. Nakama menu → **Connect Claude Code…** → the review shows only the usual ten events, with no
   probe note → confirm.
4. Remove the throwaway setup:

   ```bash
   rm -f ~/nakama-probe-play/.mcp.json ~/nakama-probe-play/.claude/settings.json
   ```

5. If you normally run Nakama from another checkout, Disconnect and Connect from there, so the
   hooks run that checkout's helper again.

Even without step 7, a build without the switch leaves the extra hooks alone: its launch check does
not count them as drift. Only its Disconnect, or a Connect after one, removes them.
