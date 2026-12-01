# HKH-P1b: second capture (compaction, sub-agents, elicitation, `AskUserQuestion`)

- **Date and versions:** 2026-11-30. macOS 26.4.1. Claude Desktop 7.37095.0 with its bundled
  Claude Code 2.1.331 (Agent SDK 0.3.331). Terminal Claude Code: **inferred, not recorded**. The
  records carry no version, and 2.1.332 was installed when this was written, the same day. Nakama `main` at `145c902`, with the
  probe's extra hooks (#190).
- **Issue:** [#189](https://github.com/atlowChemi/nakama/issues/189): the questions HKH-P1
  ([#21](https://github.com/atlowChemi/nakama/issues/21), closed with its write-up) left open
- **Question:**
  - which of `Elicitation`, `ElicitationResult`, `PostToolBatch`, `PreCompact`, `PostCompact`,
    `SubagentStart` and `SubagentStop` fire, per Claude Code version, and with which fields;
  - whether `SessionStart` (`compact`) fires mid-turn, and what follows it;
  - `AskUserQuestion`'s payload, and how it resolves;
  - whether two permission prompts can be open at once, and what ties a sub-agent's
    `PermissionRequest` to its call.

## Setup

**The capture.** The owner ran the steps under [To run](#to-run) with all 17 hooks installed (the
usual ten plus the seven above, all sync). The capture holds 223 records, none incomplete, from
four sessions:

| Label | Launcher | Role                                                                                            |
| ----- | -------- | ----------------------------------------------------------------------------------------------- |
| D1    | Desktop  | S1, S3–S7                                                                                       |
| T1    | terminal | S1, S3–S7                                                                                       |
| T2    | terminal | S2 only, with `CLAUDE_CODE_AUTO_COMPACT_WINDOW=100000` and `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=50` |

The fourth session was a Desktop work session outside the probe folder, which fired two prompts and
two `Stop`s. It was left out, as in [HKH-P1](HKH-P1-permission-events.md#setup). The capture was
read in place, and deleted afterwards.

**Fixtures.** [`fixtures/hkh-p1b/`](fixtures/hkh-p1b/), one per scenario and launcher, in the
format of [`fixtures/README.md`](fixtures/README.md). Large outputs (a `Read`'s file, `ToolSearch`
results), compaction summaries and the sub-agent's prompt are placeholders.

## Observations

Session labels (D1, T1, T2) are the fixtures'; S1 to S7 are the scenarios. Times are in seconds from
the scenario's first hook unless a table says otherwise. All seven hooks fired in both launchers. Every
helper run took at most 1.4 ms, so installing them sync cost nothing noticeable.

### Compaction (S1, S2)

**Manual `/compact`.** In both launchers: `PreCompact` (`trigger: "manual"`), then a
`SubagentStop` whose `agent_type` is `""`, then `SessionStart` (`source: "compact"`), then
`PostCompact` (`trigger: "manual"`, `compact_summary`). It took 5.0 s in Desktop and 11.8 s in the
terminal. `/compact` fires **no `UserPromptSubmit` and no `Stop`**, and its hooks carry a new
`prompt_id`, so no turn opens or closes around it.

**Auto-compaction mid-turn (S2, terminal).** One prompt, one `prompt_id`, all of this inside it.
Times are in seconds from the turn's `UserPromptSubmit`:

| s    | Hooks                                                                                                                  |
| ---- | ---------------------------------------------------------------------------------------------------------------------- |
| 0    | `UserPromptSubmit`                                                                                                     |
| 1.8  | `Read` 1 (`PreToolUse`, `PostToolUse`, `PostToolBatch`), then `PreCompact` (`auto`) 30 ms later: no compaction follows |
| 4.9  | `Read` 2, then `PreCompact` (`auto`)                                                                                   |
| 19.0 | `SubagentStop` (`agent_type: ""`), `SessionStart` (`compact`), `PostCompact` (`auto`): compaction 1, 13.8 s            |
| 21.7 | `Read` 3, `PreCompact`; at 37.0 compaction 2                                                                           |
| 38.4 | `Read` 4, `PreCompact`; at 52.6 compaction 3                                                                           |
| 53.9 | `Read` 5, then **`StopFailure`** (`error: "invalid_request"`) 40 ms after its `PostToolBatch`                          |
| 114  | `Notification` (`idle_prompt`), 60 s later                                                                             |

- **Compaction happens mid-turn**, between tool calls, right after a `PostToolBatch`.
  `SessionStart` (`compact`) and `PostCompact` fire inside the turn, and the turn goes on with the
  next tool call under the same `prompt_id`.
- **No `Stop` fired.** Claude Code gave up with "Autocompact is thrashing" on screen, which reaches
  hooks only as `StopFailure` with the generic `invalid_request`. The sixth file was never read.
- **`PreCompact` does not always mean a compaction.** The first one had no `PostCompact`. In all,
  there were four `PreCompact` (`auto`) and three compactions.
- **A compaction reports as a sub-agent.** Every compaction, manual or auto, fired a
  `SubagentStop` with `agent_type: ""` and an `agent_id`, but no `SubagentStart`. Its
  `last_assistant_message` is the compaction summary, the same text as `PostCompact`'s
  `compact_summary`.

### `AskUserQuestion` (S3)

- `PreToolUse` carries `tool_input.questions[]`. Each entry has `question`, `header`,
  `multiSelect`, and `options[]` with a `label` and `description` each.
- **A `PermissionRequest` for `AskUserQuestion` fires 2 to 5 ms after `PreToolUse`**, with the
  same `tool_input`, in both launchers.
- If the question is still open 6 s later, `Notification` (`permission_prompt`) follows. In
  Desktop its message reads "Claude needs your permission to use AskUserQuestion".
- **Answered:** `PostToolUse` carries `tool_input.answers` and `tool_response.answers`, mapping
  each question's text to the chosen label (plus an empty `annotations` in the terminal). Then
  `Stop`.
- **Dismissed with Esc:** no hook at all, in both launchers, until the next prompt. This is the
  same as Esc at a permission prompt in HKH-P1.

### A sub-agent (S4)

In both launchers the model started the sub-agent in the background:

- `PreToolUse` and `PostToolUse` for `Agent` came 10 to 30 ms apart.
  `tool_response.status: "async_launched"`, `isAsync: true` and `agentId` mark it as backgrounded.
- `SubagentStart` (`agent_id`, `agent_type: "general-purpose"`) and `PostToolBatch` followed.
- **The main turn's `Stop` fired next**, 1.3 to 2.2 s later. Its `background_tasks` lists
  `{type: "subagent", status: "running", agent_type, id, description}`.

Only then came the sub-agent's own calls:

- `PreToolUse`, `PermissionRequest`, `PostToolUse` and `PostToolBatch` each carry `agent_id` and
  `agent_type`. The `Notification` (`permission_prompt`) for its prompt (Desktop, 6.0 s) carries
  neither.
- Then `SubagentStop`, with `agent_type`, `agent_transcript_path` and `last_assistant_message`.

**So a permission prompt was open after the turn's `Stop`**, in both launchers.

When the sub-agent finished, Claude Code started a turn of its own: a `UserPromptSubmit` whose
`prompt` begins with `<task-notification>`, followed by `Stop`. In the terminal, the owner's next
prompt was typed during that turn. It fired `UserPromptSubmit` with **the same `prompt_id`**, a
`Stop` followed, and then its tool calls ran under a new `prompt_id`, with no `UserPromptSubmit`
of their own.

### Several calls in one message (S5)

The model sent three `Bash` calls in one message: the `PostToolBatch` lists all three. Claude
Code still handled them **one at a time**:

- call 2's `PreToolUse` fired only after call 1's `PostToolUse`;
- each call had its own `PermissionRequest`, plus a `Notification` 6 s later while still
  unanswered.

**No two prompts of this batch were ever open at once.** A single `PostToolBatch` closed the batch,
then `Stop`. This covers one agent's batch only. A main agent and a background sub-agent, or two
sub-agents, each with a prompt open at the same time, were not tested.

**Denying the second call ended the turn.** After its `PermissionRequest`, nothing fired for the
third call: no `PreToolUse`, no `PermissionRequest`, no `PostToolBatch`, no `Stop`. The next hook
was the next prompt, in both launchers. Neither the second nor the third file was created.

### A call a deny rule refuses (S6)

`PreToolUse`, then `PostToolBatch` 0.2 s later, and nothing in between: no `PermissionRequest`,
no `Notification`, no `PostToolUse` or `PostToolUseFailure`. The batch's entry for the call has
`tool_response` set to Claude Code's text, "Permission to use Bash with command … has been
denied." The turn then went on and ended with `Stop`.

**`PostToolBatch` is the only hook that settles such a call.** But no attention was ever opened for
it, since no `PermissionRequest` fired.

### MCP elicitation (S7)

**Terminal:**

- `PreToolUse` and `PermissionRequest` for `mcp__probe-elicit__ask_color`, with a
  `Notification` 6 s later.
- After Allow, `Elicitation` fired with `mcp_server_name`, `mode: "form"`, `message` and
  `requested_schema`, and the form was shown.
- `ElicitationResult` followed when the owner answered: `accept` with `content` after 6.9 s, and
  `decline` without `content` after 3.6 s.
- Each answer was followed by `Notification` with the new type `elicitation_response` ("Elicitation
  response for server … : accept"), then `PostToolUse` and `Stop`.
- **No `Notification` fired while the form was open**, not even after 6.9 s.

**Desktop:**

- **No form appeared.** In each of three calls, after the tool's permission was allowed,
  `Elicitation` fired as in the terminal. Then `ElicitationResult` with `action: "decline"` came
  **21 to 26 ms later**, followed by `Notification` (`elicitation_response`, decline) and a normal
  `PostToolUse` whose result was the server's own "action: decline" text. No `PostToolUseFailure`
  fired, and no permission was denied.
- Nakama's helper printed nothing for these hooks. The Claude Code docs say that means "no
  decision", so the decline did not come from a hook. The terminal run used the same sync hooks
  and the same helper, and it showed the form, which confirms the hooks did not cause the decline.
  Desktop declined on its own: its Code tab shows no MCP forms.
- A fourth call got only `PreToolUse` and `PermissionRequest`, and nothing after, which matches a
  denied permission (HKH-P1).

### Other fields

- **`PostToolBatch`:** carries `tool_calls[]` with each call's `tool_name`, `tool_input`,
  `tool_use_id` and full `tool_response`, plus `agent_id` and `agent_type` inside a sub-agent. So
  it repeats every call's output. One `Read` batch was 61.7 KB, as large as its `PostToolUse`. It
  fires after every batch, single calls included.
- **`Notification` types seen:** `permission_prompt` (8), `elicitation_response` (5) and
  `idle_prompt` (1, terminal). The fixtures hold seven of the `permission_prompt`s; the eighth
  came from S1's setup command in Desktop, before `/compact`, which no fixture covers.

## Answer

**Yes, all of it.** All seven hooks fire in Claude Code 2.1.331 (Desktop) and in the terminal's
version.

- **`SessionStart` (`compact`):** fires mid-turn, during an auto-compaction between tool calls.
  The turn goes on afterwards, so HKH-2's mapping to `session.updated` is right.
  - Neither kind of compaction fires `Stop`. The manual one opens no turn at all, and thrashing
    ends in `StopFailure`.
  - `PreCompact` can fire without a compaction following.
- **`AskUserQuestion`:** a `PreToolUse` with the questions, plus a `PermissionRequest` for the
  same call. It is answered through `PostToolUse` (`answers`); dismissing it fires nothing.
- **Two permission prompts at once:** not within one agent's batch. Claude Code asks for a batch's
  calls one at a time, and a denial ends the batch with no hook for the rest. A main agent and a
  background sub-agent each with a prompt open at once was not tested.
- **A sub-agent's `PermissionRequest`:** carries `agent_id` and `agent_type`, as its `PreToolUse`
  does. With `tool_input`, they tie the two together.
- **Background sub-agents:** a background sub-agent can ask for permission after the turn's
  `Stop`, so its attention must outlive the turn. It closes only on its own call's events, or on
  that sub-agent's `SubagentStop` (Q48).
- **Elicitation:** a real wait in the terminal. In Desktop, it is declined 21 to 26 ms after it
  opens.

## Consequences

- **HKH-3** (plan updated):
  - `AskUserQuestion`'s `PermissionRequest` joins the question opened by its `PreToolUse`, through
    the same digest match. It does not open a permission attention.
  - `Elicitation` and `ElicitationResult` open and close a question.
  - `agent_id` joins the match key.
  - An attention opens even after the turn's `Stop`.
  - `PostToolBatch` is dropped: the only calls it settles never opened an attention.
- **HKH-6** (plan updated):
  - Compaction never changes turn state. `PostCompact` does not end a turn: a manual one has none
    to end, and an auto one is mid-turn.
  - Sub-agents are tracked by `agent_id` from `SubagentStart` and `SubagentStop`, and an empty
    `agent_type` (a compaction) is ignored.
- **INS-8** (plan updated): install `Elicitation`, `ElicitationResult`, `SubagentStart` and
  `SubagentStop`, all async (the helper never decides). `PostToolBatch` is not worth its payloads,
  and `PreCompact`/`PostCompact` are needed only if HKH-6 shows a compacting state.
- **Spec questions:**
  - **Q4:** gains the `AskUserQuestion` and sub-agent rules.
  - **Q7:** gains the batch and `PostToolBatch` findings. Rule 2 is tested within one agent's
    batch only. The question also now affects PRD 04's additional-hooks table.
  - **Q47** (new): Desktop's instant elicitation decline, and notification grace.
  - **Q48** (new): background sub-agents after `Stop`, and the `<task-notification>` prompt.
- **Plan 09** (RPL-1, RPL-2) and **Q8:** `AskUserQuestion`'s `PermissionRequest` is not held,
  and gets no Allow or Deny.
- **Q44:** Desktop's `SessionStart` (`compact`) carries `session_title` too.
- **#21**, closed with the HKH-P1 write-up, has no open question left once this lands.

## To run

The steps the owner followed for this capture.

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
