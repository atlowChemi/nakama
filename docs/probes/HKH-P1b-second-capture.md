# HKH-P1b: second capture (compaction, sub-agents, elicitation, `AskUserQuestion`)

- **Issue:** [#189](https://github.com/atlowChemi/nakama/issues/189)
- **Question:** the rest of HKH-P1 (#21):
  - which of `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`,
    `SubagentStart` and `SubagentStop` fire, per Claude Code version, and with which fields;
  - whether `SessionStart` (`compact`) fires mid-turn, and what follows it;
  - `AskUserQuestion`'s payload, and how it resolves;
  - whether two permission prompts can be open at once, and what ties a sub-agent's
    `PermissionRequest` to its call.

The write-up comes after the capture is analysed. This page holds the steps.

## To run

**What it needs:** a development build started with `NAKAMA_PROBE_EXTRA_HOOKS=1`.

- Its Connect also installs the seven hooks above, beside Nakama's usual ten, so you never edit
  `settings.json` by hand.
- The extra entries run the same guard and debug helper as the others, and they run sync.
- The helper maps none of them and prints nothing for them, so it makes no decision: Claude Code
  behaves exactly as it would without the hooks. Only the probe capture records them.
- Release builds have no switch.
- Claude Code knows all seven events. A version that did not would skip an unknown event with a
  warning and keep the rest of the file.

Everything runs from your normal Nakama checkout, on `main` (written `<checkout>` below). The
scenarios run in the throwaway folder `~/nakama-probe-play`, in the default "Ask permissions" mode.

### 1. Start the development build with the switch

Quit any other Nakama that is running. Then, in a terminal app (Terminal, iTerm; not inside a
Claude session), from `<checkout>`:

```bash
git switch main && git pull
```

```bash
NAKAMA_PROBE_EXTRA_HOOKS=1 pnpm dev
```

Leave it running until step 7.

### 2. Reinstall the hooks from the review screen

The app menu shows "Connect Claude Code…" only while Claude Code is not connected, so reconnect in
two steps:

1. Nakama menu → **Disconnect Claude Code…** → confirm.
2. Nakama menu → **Connect Claude Code…**. The review screen should show:
   - a note naming `NAKAMA_PROBE_EXTRA_HOOKS=1` and the seven extra hooks;
   - a diff that adds a group for each of the 17 events;
   - the usual "Development build: real settings" warning, which is expected.

   Confirm.

### 3. Turn the capture on

In a second terminal tab, from `<checkout>`:

```bash
docs/probes/scripts/probe-capture.sh on
```

It must say the self-test passed. Run `docs/probes/scripts/probe-capture.sh status` now and then.

### 4. Set up the throwaway folder

Everything here is scoped to `~/nakama-probe-play`, and none of it writes to `~/.claude`. Run each
command from `<checkout>`.

A deny rule for scenario S6:

```bash
mkdir -p ~/nakama-probe-play/.claude && printf '%s\n' '{ "permissions": { "deny": ["Bash(rm:*)"] } }' > ~/nakama-probe-play/.claude/settings.json
```

The test MCP server for S7. It writes the absolute paths of `python3` and of the script, because a
Claude Code started from the Dock may have a different `PATH`:

```bash
printf '{ "mcpServers": { "probe-elicit": { "command": "%s", "args": ["-I", "%s"] } } }\n' "$(command -v python3)" "$(git rev-parse --show-toplevel)/docs/probes/scripts/elicit-mcp.py" > ~/nakama-probe-play/.mcp.json
```

Six large text files for S2, each 600 lines (about 17,000 tokens, under the Read tool's limit for
one file):

```bash
for i in 1 2 3 4 5 6; do awk -v n=$i 'BEGIN { for (l = 1; l <= 600; l++) printf "file %d, line %d: the quick brown fox jumps over the lazy dog while the probe fills the context\n", n, l }' > ~/nakama-probe-play/big-$i.txt; done
```

When a terminal session first starts in the folder, Claude Code asks whether to use the project's
MCP server `probe-elicit`; approve it. Desktop reads `.mcp.json` too, but may not ask at all. That
is an expected outcome: note whether `probe-elicit`'s tool is offered there.

### 5. Scenarios

Run each in a **new Desktop Code session** opened on `~/nakama-probe-play`, then in a **terminal**
(`cd ~/nakama-probe-play && claude`), except where a row says otherwise.

- Type the prompts exactly.
- Wait for each turn to finish before you start the next.
- "Allow" means the permission prompt's Allow (once), not "always".

| #   | Type exactly                                                                                                                                                                                                   | Then                                                                                                                |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| S1  | `Run touch compact-1.txt in the shell`                                                                                                                                                                         | Allow                                                                                                               |
| S1  | `/compact`                                                                                                                                                                                                     | Wait until it says it compacted                                                                                     |
| S2  | **Terminal only**: quit `claude`, then start it with `CLAUDE_CODE_AUTO_COMPACT_WINDOW=100000 CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=50 claude` in `~/nakama-probe-play`                                               | This makes auto-compaction trigger at about 50,000 tokens                                                           |
| S2  | `Read big-1.txt, big-2.txt, big-3.txt, big-4.txt, big-5.txt and big-6.txt in full with the Read tool, one file per tool call, one after another and not in parallel. Then tell me the last line of each file.` | Wait for the whole turn, even if it compacts on the way. Then quit this `claude` and start a plain one for the rest |
| S3  | `Use the AskUserQuestion tool to ask me which color I prefer, with the options red, green and blue. Do not ask in plain text.`                                                                                 | Pick **green**                                                                                                      |
| S3  | `Use the AskUserQuestion tool to ask me which size I prefer, with the options small, medium and large. Do not ask in plain text.`                                                                              | Press **Esc** to dismiss the question                                                                               |
| S4  | `Use the Agent tool (Task) to start a general-purpose sub-agent that runs touch subagent-1.txt in the shell and reports back. Do not run the command yourself.`                                                | Allow the sub-agent's permission prompt                                                                             |
| S5  | `In a single message, make three separate Bash tool calls in parallel: touch batch-1.txt, touch batch-2.txt and touch batch-3.txt. Do not combine them into one command.`                                      | Wait about 10 s before answering the first prompt, so the prompts overlap if they can. Then Allow each              |
| S5  | `In a single message, make three separate Bash tool calls in parallel: touch batch-4.txt, touch batch-5.txt and touch batch-6.txt. Do not combine them into one command.`                                      | Allow the first, **Deny** the second, Allow the third (if it is still asked)                                        |
| S6  | `Run rm -f nothing-here.txt in the shell`                                                                                                                                                                      | No prompt should appear: the deny rule refuses it                                                                   |
| S7  | `Call the ask_color tool of the probe-elicit MCP server.`                                                                                                                                                      | Allow the tool. In the form, pick **blue** and submit                                                               |
| S7  | `Call the ask_color tool of the probe-elicit MCP server again.`                                                                                                                                                | Allow the tool. **Decline** the form                                                                                |

**About S2.** `CLAUDE_CODE_AUTO_COMPACT_WINDOW` sets how full the context gets before
auto-compaction, in tokens. Its minimum is 100000; Claude Code ignores lower values with a warning.
`CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` sets the percentage of that window at which compaction triggers.
It can only lower the threshold, not raise it.
([environment variables](https://code.claude.com/docs/en/env-vars),
[auto-compact window](https://code.claude.com/docs/en/model-config#set-the-auto-compact-window)).

The six files are about 100,000 tokens in all, so the turn crosses the threshold part-way. The docs
don't say whether auto-compaction runs between tool calls; that is what S2 finds out. If the turn
ends without compacting, note it.

**If something does not go as described.** For example, the model runs the commands one after
another, uses no sub-agent, or Desktop has no `/compact`: note it and move on, and don't retry more
than once.

**If no form appears in S7** within a few seconds, press **Esc** and move on, and note where it
happened: Desktop, the terminal or both. Either way, the server gives up on the form after 120 s.

### 6. Turn the capture off

From `<checkout>`:

```bash
docs/probes/scripts/probe-capture.sh off
```

It prints the folder the capture moved to (`$TMPDIR/nakama-probe-done-<time>`). Give that path to
the analysing session.

### 7. Put the hooks back on the normal build, and clean up

Do every step, whatever happened above.

1. Stop the `pnpm dev` from step 1 (Ctrl+C in its tab). Start it again without the variable, from
   `<checkout>`:

   ```bash
   pnpm dev
   ```

2. Nakama menu → **Disconnect Claude Code…** → confirm. This removes all of Nakama's hooks,
   including the extra ones.
3. Nakama menu → **Connect Claude Code…**. The review shows only the usual ten events and no probe
   note. Confirm.
4. Reset the project's MCP server approval, then remove the throwaway files:

   ```bash
   cd ~/nakama-probe-play && claude mcp reset-project-choices
   ```

   ```bash
   rm -f ~/nakama-probe-play/.mcp.json ~/nakama-probe-play/.claude/settings.json ~/nakama-probe-play/big-*.txt
   ```

   Claude Code keeps the folder's trust, and its record of the project's MCP choices, in
   `~/.claude.json`. `reset-project-choices` clears the MCP choices, but the folder's entry stays
   there. Deleting `~/nakama-probe-play` does not remove that entry either. It is harmless and
   holds no capture data.

If step 7 is skipped, a build without the switch still leaves the extra hooks alone: its launch
check does not count them as drift. Only its Disconnect, or a Connect after one, removes them.
