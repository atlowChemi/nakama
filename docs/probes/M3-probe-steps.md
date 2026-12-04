# M3 probes: steps for one sitting

The four M3 probes, run by hand in one sitting with the kit
[`scripts/m3probe.py`](scripts/m3probe.py):

| Probe                                                          | Question                                                                     | Plan                                                                                     |
| -------------------------------------------------------------- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| CNV-P1 ([#50](https://github.com/atlowChemi/nakama/issues/50)) | Which transcript line types and fields the conversation view needs           | [Plan 08](../plans/08-conversation-view.md#cnv-p1--probe-transcript-line-types)          |
| RPL-P1 ([#57](https://github.com/atlowChemi/nakama/issues/57)) | Can a `PermissionRequest` hook hold its answer, and which output is honoured | [Plan 09](../plans/09-replies.md#rpl-p1--probe-permission-hold)                          |
| RPL-P2 ([#58](https://github.com/atlowChemi/nakama/issues/58)) | What happens to a peer message sent to a session that bypasses permissions   | [Plan 09](../plans/09-replies.md#rpl-p2--probe-messages-to-bypass-permissions-sessions)  |
| RPL-P3 ([#59](https://github.com/atlowChemi/nakama/issues/59)) | Does a peer message answer a pending `AskUserQuestion`                       | [Plan 09](../plans/09-replies.md#rpl-p3--probe-answering-askuserquestion-with-a-message) |

**Time:** about 50 minutes with the Desktop rows, about 30 without. **You need:** a terminal app
(Terminal or iTerm, not a Claude session), Claude Desktop, a browser to sign in, and this branch.
**Nothing here needs Nakama:** it can be running or not.

## Pausing

You can split the sitting across breaks or days.

**Safe to stop between tables**, after the whole of a table (Setup counts as one).

- The capture stays in `~/nakama-m3-probe/capture/` until cleanup. It is not a temporary folder, so
  a restart keeps it.
- The hooks run only for sessions in the probe config and the probe folder, so nothing else is
  recorded meanwhile.
- Before a long break, run `m3 collect`. It copies the transcripts so far, and a later `collect`
  keeps those copies even if a transcript has gone by then.

**Don't stop:**

- **In the middle of a row.** Above all, not during an RPL-P1 hold: between `m3 hold` and the
  `HOLD answered` line. If you must, run `m3 disarm`. A hold that no request took is dropped after
  10 minutes anyway.
- **Between RPL-P2's B-D2 and B-D3.** The wait of 6 minutes or more is the measurement. If it is
  cut short, run B-D2 again when you resume.
- **Before the end, never run `m3 cleanup`.** It closes the capture, and the kit refuses to go on
  after it.

**To resume:**

1. **Control:** `cd <checkout> && git switch probe/m3`. Then run the `alias m3=…` line from S2
   again: a new tab has no alias. The hooks run their own copy of the script in
   `~/nakama-m3-probe/bin`, so the branch you used in between does not matter to them.
2. **Control:** `m3 status`. It should say `armed: nothing` (otherwise run `m3 disarm`) and
   `Desktop hooks: yes`.
3. **Watch:** if the tab is closed, run `~/nakama-m3-probe/bin/m3probe.py watch` again.
4. **CLI:** if `claude` is still running in the CLI tab, keep using it. Otherwise start a new one
   from the checkout:
   - `docs/probes/scripts/m3probe.py cli`;
   - or `docs/probes/scripts/m3probe.py cli --bypass` if you are inside RPL-P2, after B-1.

   You don't sign in again: the separate login stays until cleanup. Any table can start in a new
   session.

5. **Desktop:** keep using the probe session if it is still in the sidebar. Otherwise open a new one
   on `play-desktop`, as in S8 (or as in B-D1, inside RPL-P2).
6. **Before any `m3 send`:** type `Say hi` in each session you will message. A restarted or resumed
   session has a new inbox socket, and the hooks learn it from the session's next hook. Then
   `m3 sessions` must show that session ending `inbox ok`.

## What the kit does

Everything lives in one throwaway folder, `~/nakama-m3-probe/`:

| Folder          | What it is                                                                                                                         |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `config/`       | `CLAUDE_CONFIG_DIR` for the terminal sessions: its own `settings.json` with the probe's hooks, its own login, its own transcripts  |
| `play-cli/`     | The folder terminal sessions run in                                                                                                |
| `play-desktop/` | The folder Desktop sessions run in. Its `.claude/settings.json` holds the probe's hooks (Desktop rows only)                        |
| `bin/`          | A copy of `m3probe.py`: the hooks run it                                                                                           |
| `capture/`      | What the hooks record (payloads, timings, the live log `events.log`), your notes, the messages sent, and copies of the transcripts |

- **The hooks record every hook run** (14 events) and print nothing, except for
  `PermissionRequest`: there they print `{}` (no decision) unless you armed a hold with
  `m3 hold`. A hold applies to the next `Bash` permission request only (or the tool named with
  `--tool`): the hook waits the given seconds, then prints allow, deny, deny with `interrupt`,
  nothing, or `{}`. For `AskUserQuestion` it can also allow with an answer (`question:LABEL`,
  rows Q-6 to Q-9). It logs when it was
  stopped early, and by which signal.
- **`m3 send` posts a peer message** to a probe session's inbox socket
  (`CLAUDE_CODE_MESSAGING_SOCKET`, from the hooks), as Nakama will: one line, no token. It only
  ever posts to sessions whose folder is inside `~/nakama-m3-probe`. `m3 send cli` and
  `m3 send desktop` refuse when more than one such session is live; send by session id prefix
  then.
- **Setup starts sessions in the default permission mode** (`permissions.defaultMode` in the
  probe's own settings files only).
- **The capture is private.** It holds whole prompts and tool output. It stays on your Mac; the
  analysis commits only sanitized fixtures.

## Isolation

**Terminal sessions are fully isolated.** `m3 cli` starts Claude Code with
`CLAUDE_CONFIG_DIR=~/nakama-m3-probe/config`. The docs say every `~/.claude` path, `.claude.json`
and the macOS Keychain entry then move to that folder
([Claude directory](https://code.claude.com/docs/en/claude-directory),
[authentication](https://code.claude.com/docs/en/authentication)). The INS-P1 probe confirmed the
two files move. Its hooks are installed only there, and Nakama's hooks in your real
`~/.claude/settings.json` do not run for these sessions.

- **You sign in again, once.** The new config has no login: Claude Code's first-run screens ask you
  to pick a theme, sign in in the browser, and trust the folder. That login is kept apart from your
  normal one, and `m3 cleanup` signs it out (`claude auth logout` with the same
  `CLAUDE_CONFIG_DIR`).
- **Sign in with your Claude subscription.** The docs say separate config folders do not keep
  _Console_ sign-ins without an API key apart. If your normal Claude Code uses a Console account,
  stop and tell the analysing session.
- Auto-update is off for these sessions (`DISABLE_AUTOUPDATER=1`), so they never update your
  installed Claude Code.

**Desktop sessions cannot be isolated the same way.** Desktop's bundled Claude Code reads your
real `~/.claude`. Moving it would mean quitting Desktop (which stops every Desktop session,
including the ones running this work) and starting it from a terminal with `CLAUDE_CONFIG_DIR` set.
Whether Desktop passes that on, and how its login behaves then, is untested. **Instead, approved by
the maintainer on 2026-12-03:** the hooks go in the throwaway folder's project settings
(`play-desktop/.claude/settings.json`), never in `~/.claude`. The maintainer accepted that Claude
Code writes these throwaway sessions' transcripts into the real `~/.claude/projects`, as for any
Desktop session in a new folder. What it touches:

| Where                                                       | What                                                              | After cleanup                                                                                                                                                                                                                                                                                                                                          |
| ----------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `~/.claude/projects/<play-desktop folder>/`                 | The Desktop sessions' transcripts (Claude Code writes them)       | `m3 cleanup` deletes exactly `<session id>.jsonl` and its `<session id>/` folder for each probe Desktop session the hooks saw (launched by Desktop, run in `play-desktop`), and only once its copy is in the capture. It prints every path first and asks. Nothing else in `~/.claude/projects` is deleted; the folder itself only if it is then empty |
| `~/.claude/<kind>/<session id>…` (file history and similar) | Per-session files Claude Code keeps                               | Listed by those sessions' ids, then deleted only if you say yes to that list too                                                                                                                                                                                                                                                                       |
| `~/.claude.json`                                            | An entry for `play-desktop` under `projects` (folder trust)       | Stays. Harmless; editing that file while Claude runs is not safe                                                                                                                                                                                                                                                                                       |
| Desktop's session list                                      | The probe sessions                                                | You archive them (step F-2)                                                                                                                                                                                                                                                                                                                            |
| Nakama, if it is connected                                  | Its own hooks fire for these sessions too, so they show in Nakama | Nothing to undo; the kit never touches `~/.nakama`                                                                                                                                                                                                                                                                                                     |

Never touched: `~/.claude/settings.json` (setup records its hash and cleanup checks it is
unchanged), `~/.nakama`. (To run without the Desktop part, `m3 setup` without `--desktop` and skip
every row marked **Desktop**; the write-ups would then cover the terminal only.)

## Tabs

| Name        | What                                                                                                  |
| ----------- | ----------------------------------------------------------------------------------------------------- |
| **Control** | A terminal tab in your Nakama checkout, on branch `probe/m3`. All `m3 …` commands run here            |
| **Watch**   | A terminal tab that shows the live log: each hook, each hold with a tick every 5 s, each message sent |
| **CLI**     | A terminal tab running the isolated `claude`                                                          |
| **Desktop** | Claude Desktop, Code tab                                                                              |

**Notes.** Where a row says _Note_, record what you saw from the Control tab, for example
`m3 note P1-3 "prompt shown at once; ran at 60 s"`. Notes are stamped with the time, so they line
up with the hooks. Short is fine. If something does not happen as a row describes, note it and move
on; don't retry more than once.

**Prompts.** Type them exactly. Wait for each turn to finish before the next row, unless the row
says otherwise. "Yes" or "Allow" means once, never "always" or "don't ask again".

## Setup

| #   | Where   | Do or type exactly                                                                                                                                                | You should see                                                                                                                                                                                                                                                                                                                                                                                                 |
| --- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| S1  | Control | `cd <checkout> && git fetch origin && git switch probe/m3`                                                                                                        | `Switched to branch 'probe/m3'`                                                                                                                                                                                                                                                                                                                                                                                |
| S2  | Control | `alias m3="$PWD/docs/probes/scripts/m3probe.py"`                                                                                                                  | Nothing                                                                                                                                                                                                                                                                                                                                                                                                        |
| S3  | Control | `m3 setup --desktop` (or `m3 setup` if you skip the Desktop part)                                                                                                 | `terminal sessions: CLAUDE_CONFIG_DIR=…/nakama-m3-probe/config, 14 hooks, default permission mode, dialogExpiry 60s`, `Desktop sessions: project hooks and the default permission mode in …`, `Claude Code: 2.1.…`                                                                                                                                                                                             |
| S4  | Watch   | `~/nakama-m3-probe/bin/m3probe.py watch`                                                                                                                          | `following …/events.log` and `setup done`. Leave it open                                                                                                                                                                                                                                                                                                                                                       |
| S5  | CLI     | `cd <checkout> && docs/probes/scripts/m3probe.py cli`                                                                                                             | `starting Claude Code in …/play-cli with CLAUDE_CONFIG_DIR=…`, then Claude Code's first-run screens: pick a theme (Enter), sign in with your Claude subscription (a browser tab opens; approve), trust the folder (Yes). Accept defaults for anything else. Watch: `cli <id> SessionStart source=startup`                                                                                                      |
| S6  | CLI     | `Say hi`                                                                                                                                                          | A reply. Watch: `UserPromptSubmit … permission_mode=default`, then `Stop`. **If the mode is not `default`** (for example `auto`), press Shift+Tab until the session shows no mode, `Say hi` again, and _note_ it; don't go on until Watch shows `permission_mode=default`. If Claude Code warned about a setting (`dialogExpiry`), _note_ it                                                                   |
| S7  | Control | `m3 sessions`                                                                                                                                                     | A `cli` row ending `inbox ok`. If it says `no inbox: …`, _note_ it: rows that use `m3 send` cannot run                                                                                                                                                                                                                                                                                                         |
| S8  | Desktop | Code tab → new session → choose the folder `~/nakama-m3-probe/play-desktop` (Cmd+Shift+G in the picker to type the path), mode **Ask permissions**. Type `Say hi` | A reply. If Desktop asks to trust the folder, trust it. Watch: `desktop <id> SessionStart`, `UserPromptSubmit … permission_mode=default`, `Stop` within a few seconds. **If the mode is not `default`**, choose **Ask permissions** again, `Say hi` again, and _note_ it. **If nothing shows in Watch**, Desktop is not running the folder's hooks: `m3 note S8 "no desktop hooks"` and skip every Desktop row |
| S9  | Control | `m3 sessions`                                                                                                                                                     | A `desktop` row ending `inbox ok`                                                                                                                                                                                                                                                                                                                                                                              |

Keep this CLI session and this Desktop session for RPL-P1, CNV-P1 and RPL-P3.

## RPL-P1: permission hold

**Question:** while the hook holds a permission request, does the session show its own prompt, and
what happens if you answer it during the hold? Which output is honoured, and what do nothing and
`{}` do?

**How to read Watch during a hold:** `HOLD start`, a `HOLD tick` every 5 s with the seconds since
the start, then `HOLD answered` at the end. A `HOLD signal` or `HOLD parent-gone` line means Claude
Code stopped the hook early.

| #     | Where             | Do or type exactly                                                                                                                                                 | You should see, and what to note                                                                                                                                                                                                                                                                         | Captured                                                                  |
| ----- | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| P1-1  | Control, then CLI | `m3 hold 5 allow`, then in CLI: `Run touch p1-1.txt in the shell`                                                                                                  | Watch: `HOLD start`, `HOLD answered at 5.0s`. Don't press anything. _Note_: did a permission prompt show during the 5 s? Did the command run?                                                                                                                                                            | Hook timings, the payloads, the output printed                            |
| P1-2  | Control, then CLI | `m3 hold 20 deny`, then: `Run touch p1-2.txt in the shell`                                                                                                         | Don't press anything for 25 s. If Claude then retries the command and a normal prompt shows, choose **No**. _Note_: prompt during the hold (at once, later, never)? After 20 s, did Claude report the denial, and with the hook's text "The M3 probe hook denied this call."?                            | Same                                                                      |
| P1-3  | Control, then CLI | `m3 hold 60 allow`, then: `Run touch p1-3.txt in the shell`                                                                                                        | Don't press anything for 65 s. _Note_: prompt during the hold? Did the command run at about 60 s?                                                                                                                                                                                                        | Same                                                                      |
| P1-4  | Control, then CLI | `m3 hold 60 allow`, then: `Run touch p1-4.txt in the shell`                                                                                                        | At the second `HOLD tick` (about 10 s): if a prompt is showing, choose **No**; if none is, press **Esc**. Then wait until Watch shows `HOLD answered` (at 60 s) or a `HOLD signal` line. _Note_: what you pressed, what the session did, and whether `p1-4.txt` exists (`ls ~/nakama-m3-probe/play-cli`) | Whether Claude Code stops the hook when you answer, and which answer wins |
| P1-5  | Control, then CLI | `m3 hold 0 empty`, then: `Run touch p1-5.txt in the shell`                                                                                                         | The hook prints nothing at once. _Note_: did the normal prompt show (choose **Yes**), or was the call refused without asking?                                                                                                                                                                            | Empty output's effect                                                     |
| P1-6  | Control, then CLI | `m3 hold 0 object`, then: `Run touch p1-6.txt in the shell`                                                                                                        | The hook prints `{}` at once. _Note_: prompt shown (choose **Yes**) or refused?                                                                                                                                                                                                                          | `{}`'s effect                                                             |
| P1-7  | Control, then CLI | `m3 hold 3 deny-interrupt`, then: `Run touch p1-7.txt in the shell, then say done.`                                                                                | If a normal prompt shows after the denial (a retry), choose **No**. _Note_: did the turn stop at the denial (no "done"), or did Claude go on?                                                                                                                                                            | `interrupt`'s effect                                                      |
| P1-D1 | Desktop           | `m3 hold 5 allow` (Control), then in the Desktop session: `Run touch p1-d1.txt in the shell`                                                                       | As P1-1. _Note_ the same                                                                                                                                                                                                                                                                                 | As P1-1, for Desktop                                                      |
| P1-D2 | Desktop           | `m3 hold 20 deny`, then: `Run touch p1-d2.txt in the shell`                                                                                                        | As P1-2 (a retry's prompt: **Deny**)                                                                                                                                                                                                                                                                     | Same                                                                      |
| P1-D3 | Desktop           | `m3 hold 60 allow`, then: `Run touch p1-d3.txt in the shell`                                                                                                       | As P1-3                                                                                                                                                                                                                                                                                                  | Same                                                                      |
| P1-D4 | Desktop           | `m3 hold 60 allow`, then: `Run touch p1-d4.txt in the shell`                                                                                                       | At the second `HOLD tick` (about 10 s): if Desktop shows its prompt, choose **Deny**; if not, press the **Stop** button. Then as P1-4 (`ls ~/nakama-m3-probe/play-desktop`)                                                                                                                              | Same                                                                      |
| P1-D5 | Desktop           | **Only if Nakama is not connected** (its menu shows "Connect Claude Code…"); otherwise skip D5 and D6. `m3 hold 0 empty`, then: `Run touch p1-d5.txt in the shell` | As P1-5. (A connected Nakama runs its own `PermissionRequest` hook, which prints `{}` and would hide this result.)                                                                                                                                                                                       | Same                                                                      |
| P1-D6 | Desktop           | Same condition. `m3 hold 0 object`, then: `Run touch p1-d6.txt in the shell`                                                                                       | As P1-6                                                                                                                                                                                                                                                                                                  | Same                                                                      |

If a row's request never reaches the hook (no `HOLD start` in Watch, for example because Claude
did not ask), run `m3 disarm` before the next row.

## CNV-P1: transcripts

**Question:** which line types and fields the transcripts hold, CLI against Desktop. The other
probes add more: denials and interrupts (RPL-P1), messages (RPL-P2, RPL-P3) and an answered
question (RPL-P3). Run each row in **CLI** with `m3 send cli`, then in **Desktop** with
`m3 send desktop`, except C-7 (CLI only).

| #   | Where                   | Do or type exactly                                                                                                                                                                                                                                                                                                                                                                                                                                                             | You should see, and what to note                                                                                                                                                                                    | Captured                                       |
| --- | ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------- |
| C-1 | CLI, Desktop            | `Read notes.txt, then replace the word apple with pear in it.`                                                                                                                                                                                                                                                                                                                                                                                                                 | A Read, then an edit prompt: **Yes** (Allow once)                                                                                                                                                                   | Tool call and result lines, a file edit        |
| C-2 | CLI, Desktop            | `Run ls no-such-folder in the shell.`                                                                                                                                                                                                                                                                                                                                                                                                                                          | It may run without a prompt (read-only); if asked, **Yes**. The command fails                                                                                                                                       | A tool error                                   |
| C-3 | CLI, Desktop            | `Make a todo list for this task with three items, alpha, beta and gamma, using your todo tool. Then mark alpha as done and stop.`                                                                                                                                                                                                                                                                                                                                              | A todo list or plan                                                                                                                                                                                                 | Todo or plan lines (for CNV-4's plan progress) |
| C-4 | CLI, Desktop            | `Use the Agent tool to start a general-purpose sub-agent that lists the files in this folder and reports back. Wait for its answer before you reply.`                                                                                                                                                                                                                                                                                                                          | A sub-agent runs and reports                                                                                                                                                                                        | Sub-agent lines, its own transcript            |
| C-5 | Control                 | `m3 send cli "Probe message C-5: reply with the single word received."` (then `m3 send desktop "…"` with the same text)                                                                                                                                                                                                                                                                                                                                                        | Control: `sent to cli session …: no reply`. The idle session starts a turn and answers "received". _Note_: how the message is shown (for example a dim "Message from …" line)                                       | A peer message while idle                      |
| C-6 | CLI, then Control       | `Run ping -c 25 127.0.0.1 in the shell in the foreground, then say done.` If a prompt shows, **Yes** first. Then, while it runs: `m3 send cli "Probe message C-6: when you are done, also say busy-received."`                                                                                                                                                                                                                                                                 | _Note_: was the message shown while the command ran (for example under "Waiting to be delivered")? Did Claude say "busy-received" in the same turn or in a new one?                                                 | A peer message while busy                      |
| C-7 | CLI, then new tab CLI-2 | In CLI: `/rename m3-probe-target` (if Claude Code has no `/rename`, skip C-7). Then a new tab, CLI-2: `cd <checkout> && docs/probes/scripts/m3probe.py cli`, and type: `Use ListAgents. If a session named m3-probe-target is listed, use SendMessage to send exactly this to that session and to no other: Probe message C-7 from a peer session. Reply with the word peer-received. If no session has that name, send nothing and tell me which sessions ListAgents listed.` | The first CLI session gets the message and replies; CLI-2 may report the reply. _Note_ what each shows. **If CLI-2 is about to message any other session, press Esc.** Then type `/exit` in CLI-2 and close the tab | A message from a real session, with its sender |
| C-8 | CLI, Desktop            | `/compact`                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | It says it compacted                                                                                                                                                                                                | Compaction lines                               |

## RPL-P3: answering `AskUserQuestion` with a message

**Question:** while a session waits on `AskUserQuestion`, does a peer message with an option's text
answer it, queue behind it, or get lost? The message says **green** and you pick **blue**, so the
outcome shows which one Claude got.

| #   | Where             | Do or type exactly                                                                                                                                                                                            | You should see, and what to note                                                                                                                     | Captured                              |
| --- | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| Q-1 | CLI               | `Use the AskUserQuestion tool to ask me which color I prefer, with the options red, green and blue. Do not ask in plain text.`                                                                                | The question with three options. Watch: `PreToolUse AskUserQuestion`. Don't answer yet                                                               | The question's hooks                  |
| Q-2 | Control           | `m3 send cli "green"`                                                                                                                                                                                         | Wait 20 s without touching the question. _Note_: did the question close by itself, with Claude taking "green"? Did anything show the message?        | The message during the question       |
| Q-3 | CLI               | If the question is still open, pick **blue**                                                                                                                                                                  | _Note_: what Claude answered. After its turn, did "green" arrive as a new turn (queued), or never (lost)? Wait 20 s before you decide                | `PostToolUse` answers, the transcript |
| Q-4 | CLI, then Control | `Use the AskUserQuestion tool to ask me which size I prefer, with the options small, medium and large. Do not ask in plain text.` When it shows: `m3 send cli "medium"`, wait 10 s, then press **Esc** in CLI | _Note_: after Esc, did "medium" arrive as a new turn, or not at all?                                                                                 | A message behind a dismissed question |
| Q-5 | Desktop           | Q-1 to Q-4 in the Desktop session, with `m3 send desktop`. In Q-4 use the **Stop** button if there is no Esc for the question                                                                                 | The same notes. Also _note_ whether Claude says the question went unanswered or timed out: Desktop may move on from an unanswered question by itself | Same, for Desktop                     |

## RPL-P2: messages to sessions that bypass permissions

**Question:** is a peer message to such a session held, does it expire, and can Nakama tell? The
docs say: a terminal session shows an approval dialog; a Desktop session cannot show it and keeps
the message until it expires (5 minutes by default). The probe's terminal config sets the expiry to
60 s (`dialogExpiry`); Desktop keeps your own setting.

Start with the Desktop rows, so their wait overlaps the terminal rows.

| #    | Where             | Do or type exactly                                                                                                                                                                                                                                             | You should see, and what to note                                                                                                                                               | Captured                                         |
| ---- | ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------ |
| B-D1 | Desktop           | New Code session on `~/nakama-m3-probe/play-desktop`. In the mode menu choose **Bypass permissions** if it is offered, else **Auto**; if neither is, skip the Desktop rows. Don't change Desktop's settings to get one. Type `Say hi`                          | Watch: `permission_mode=bypassPermissions` (or `auto`). _Note_ which mode you chose                                                                                            | The mode as hooks report it                      |
| B-D2 | Control           | `m3 sessions`, then `m3 send <id> "Probe message B-D2: reply with the word desktop-held."` with the id prefix of B-D1's session (the `desktop` row whose mode is `bypassPermissions` or `auto`). `m3 send desktop` refuses while two Desktop sessions are live | _Note_ the time, and what Desktop shows: nothing, a notice, or a new turn. Go on with B-1; come back at B-D3                                                                   | The send; any reply on the socket                |
| B-1  | CLI               | `/exit`, then `docs/probes/scripts/m3probe.py cli --bypass`. The first time, Claude Code asks you to accept Bypass Permissions mode: accept it. Then type `Say hi`                                                                                             | Watch: `permission_mode=bypassPermissions`                                                                                                                                     |                                                  |
| B-2  | Control, then CLI | `m3 send cli "Probe message B-2: reply with the word approved."`                                                                                                                                                                                               | An approval dialog in CLI naming the sender with a preview. Choose the option that **delivers** it. _Note_ its wording and options, and whether Claude then answers "approved" | Hold and approval, transcript lines, any hook    |
| B-3  | Control, then CLI | `m3 send cli "Probe message B-3: reply with the word declined."`                                                                                                                                                                                               | Choose the option that **declines** it. _Note_ what follows                                                                                                                    | A declined message                               |
| B-4  | Control, then CLI | `m3 send cli "Probe message B-4: reply with the word expired."`                                                                                                                                                                                                | Don't answer the dialog for 90 s. _Note_ what happens at about 60 s                                                                                                            | An expired message                               |
| B-5  | CLI, then Control | `Run ping -c 30 127.0.0.1 in the shell in the foreground, then say done.` If a prompt shows, **Yes** first. While it runs: `m3 send cli "Probe message B-5: also say busy-held."`                                                                              | _Note_: did the dialog show during the command or only after the turn? Deliver it                                                                                              | A held message while busy                        |
| B-6  | Control, then CLI | `m3 hold 5 allow`, then: `Run touch b-6.txt in the shell`                                                                                                                                                                                                      | No prompt (bypass). _Note_ whether Watch showed `HOLD start` (the hook was asked) or not. Then run `m3 disarm`                                                                 | Whether `PermissionRequest` fires in bypass mode |
| B-D3 | Desktop           | 6 minutes or more after B-D2                                                                                                                                                                                                                                   | _Note_: did "desktop-held" ever arrive? Any notice in Desktop, before or after the 5 minutes?                                                                                  | The Desktop hold's outcome                       |

## Follow-up rows: RPL-P4

These rows are probe RPL-P4 ([plan 09](../plans/09-replies.md#rpl-p4--probe-answering-askuserquestion-through-the-permission-hook)),
run on 2026-12-04 and written up in [RPL-P4](RPL-P4-askuserquestion-hook.md). They were designed
after the 2026-12-03 run, for spec questions
[Q84](../spec-questions.md#q84--answering-askuserquestion-through-the-permission-hook) (answering
`AskUserQuestion` through the permission hook) and
[Q82](../spec-questions.md#q82--who-holds-the-permission-hold-time-the-app-or-the-helper) (a hold
that ends with no decision). Run them in a new sitting, after F-5's `purge` of the first capture: Setup, these rows, then
Finish. In Desktop,
replace `cli` with the Desktop session and the CLI tab with the Desktop session.

| #    | Where             | Do or type exactly                                                         | You should see, and what to note                                                                                                                                                                            | Captured                                |
| ---- | ----------------- | -------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| P1-8 | Control, then CLI | `m3 hold 20 object`, then: `Run touch p1-8.txt in the shell`               | Don't press anything until Watch shows `HOLD answered at 20.0s`. _Note_: is the prompt still open and usable after the hook printed `{}`? Then choose **Yes**                                               | A hold that ends with no decision       |
| Q-6  | Control, then CLI | `m3 hold 3 question:Green --tool AskUserQuestion`, then the Q-1 prompt     | Watch: `HOLD answered` with the printed JSON. Don't touch the question. _Note_: did it show, then close by itself after 3 s, or stay open? What did Claude say you chose? (If it stays open, pick **Blue**) | The answer taken through `updatedInput` |
| Q-7  | Control, then CLI | `m3 hold 3 question:Purple --tool AskUserQuestion`, then the Q-1 prompt    | Purple is not an option. _Note_ what happens: refused, taken as a free answer, or the question stays open (then pick **Blue**)                                                                              | An answer that is not an option         |
| Q-8  | Control, then CLI | `m3 hold 10 question:Green --tool AskUserQuestion`, then the Q-1 prompt    | Pick **Blue** at about 5 s, during the hold. _Note_ which answer Claude got, and whether Watch shows `HOLD signal` before 10 s                                                                              | Which answer wins when both come        |
| Q-9  | Control, then CLI | `m3 hold 3 question-raw:Green --tool AskUserQuestion`, then the Q-1 prompt | The hook allows with the answers alone, without the questions. _Note_ what happens                                                                                                                          | Whether a partial input is refused      |
| Q-D  | Desktop           | P1-8 and Q-6 to Q-9 in the Desktop session                                 | The same notes. Also _note_ whether Desktop's question card closes when the hook answers                                                                                                                    | Same, for Desktop                       |

## Notes from the run

The kit was first run on 2026-12-03 ([CNV-P1](CNV-P1-transcripts.md),
[RPL-P1](RPL-P1-permission-hold.md), [RPL-P2](RPL-P2-bypass-messages.md),
[RPL-P3](RPL-P3-askuserquestion.md)). What the steps above now do differently because of it:

- **S6, S8:** both sessions started in `auto` mode, although the steps assumed the default mode. The
  owner switched each by hand. Setup now writes `permissions.defaultMode: "default"` into the
  probe's own settings files, and S6 and S8 check the mode before going on.
- **C-6, B-5:** the terminal session refused a standalone `sleep 25` and ran it in the background
  instead, so the turn ended and the message arrived in an idle session. The owner ran the row again
  with `ping` in the foreground (C-6b). Both rows now use `ping -c N 127.0.0.1` in the foreground.
- **B-D2:** with two Desktop sessions live, `m3 send desktop` picked the most recently active one.
  It now refuses, and the row sends by session id prefix.
- **F-3:** cleanup printed the separate login's status, account details included. It no longer
  does, and setup records only Claude Code's version number.
- **Pausing worked:** the run broke for about three hours between P1-D3 and P1-D4, as the Pausing
  section describes.
- One extra terminal session started during C-7 and was closed before any prompt (an aborted
  launch); the analysis ignored it. B-3's message was sent after B-4's.

The follow-up rows ran on 2026-12-04 ([RPL-P4](RPL-P4-askuserquestion-hook.md)):

- **A restart mid-run:** the computer restarted between Q-7 and Q-8. Setup was run again, Q-8 and
  Q-9 ran in a new terminal session, and the Desktop session was resumed, not started new
  (`SessionStart` `source: "resume"`). Pausing as described worked here too.
- **An unused session:** one terminal session was started and got no prompt, so it has no
  transcript (`collect` reports it missing); the analysis ignored it.
- **Q-8:** the first try had no pick, so the hook's answer won. The row was repeated with a pick.
  The `HOLD tick` at 5.1 s is the hold's 5-second tick, not a signal; Q-8 found no signal at all.
- **Desktop and the user's own hooks:** Desktop sessions also run the hooks in the user's own
  settings, so an installed Nakama ran its `PermissionRequest` hook beside the probe's. The steps
  do not record whether the Nakama app was running; note it in a future run, or disconnect Nakama
  first.
- **F-3:** a mistyped key at cleanup's last question kept one per-session file under `~/.claude`.
  Cleanup asks first and does nothing on anything but `y`; remove such a file by hand.

## Finish and clean up

Do every step, whatever happened above.

| #   | Where        | Do or type exactly                                                                                                                                                         | You should see                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --- | ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F-1 | Control      | `m3 collect`                                                                                                                                                               | One line per session with its line count, then `copied N transcripts to …/capture/transcripts`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| F-2 | CLI, Desktop | CLI: `/exit`, and close any other probe tab running `claude`. Desktop: stop each probe session if it is running, then archive it (right-click it in the sidebar → Archive) | No probe session left open. Watch: `SessionEnd` for the CLI                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| F-3 | Control      | `m3 cleanup`                                                                                                                                                               | It removes the Desktop hooks, collects again, and asks to sign the separate login out (it prints no account details): **y**. It removes `config/`, `play-cli/` and `play-desktop/`, prints exactly which probe Desktop transcripts under `~/.claude/projects` it would delete and asks: check the paths are all in the `…nakama-m3-probe-play-desktop` folder, then **y**. Then it lists other files named after those sessions' ids and asks again: **y**. A `kept (not deleted): …` line means a transcript had no complete copy: say so. Last: `~/.claude/settings.json: unchanged since setup`, and the `~/.claude.json` entries for the probe folders: `play-desktop` only (none without the Desktop rows). `play-cli` there would mean the terminal sessions were not isolated: say so |
| F-4 | —            | Tell whoever analyses the capture it is done                                                                                                                               | It reads `~/nakama-m3-probe/capture/` in place                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| F-5 | Control      | **After the write-ups are merged:** `docs/probes/scripts/m3probe.py purge` → **y**                                                                                         | `deleted …/nakama-m3-probe`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |

After cleanup, the hooks of a probe session that is somehow still open do nothing (they find the
capture closed), so such a session behaves as if they were not there. After `purge` the hook command finds no script and exits at once (printing `{}` for a permission request), so it still changes nothing; F-2 comes first anyway.

If cleanup is skipped, nothing outside `~/nakama-m3-probe` keeps running: the hooks are only in
that folder's config and project settings. The separate login stays in the Keychain until
`m3 cleanup` (or `CLAUDE_CONFIG_DIR=~/nakama-m3-probe/config claude auth logout`) signs it out.
