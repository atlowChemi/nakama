# RPL-P5: replying as the user

- **Date and versions:** 2026-12-06, macOS 26.4.1, Claude Code 2.1.332, Claude Desktop 18.35363.2.
- **Issue:** none.
- **Answer, short:** the inbox socket never carries a reply as the user's, token or not. In Claude
  Desktop, macOS Accessibility does: text set in the Code tab's message box and sent with its Send
  button, or a press on a next-step button, lands exactly like the user's own input, without
  bringing Desktop to the front or moving keyboard focus. A minimized Desktop takes a button press
  as it is; typed text needs its window restored for about 4 s. See [Results](#results).
- **Question:** how can a reply sent from Nakama reach a running Claude Code session so that the
  agent treats it as the user's own input: a typed prompt, or the answer to an end-of-turn question
  ("Merge it? Yes / Not now")? For (A) terminal sessions and (B) Claude Desktop Code-tab sessions.

## Why

Nakama posts replies to the session's inbox socket as an ordinary peer
(`crates/nakama-core/src/replies/message.rs`, PRD 09 FR-9). Claude Code wraps such a message as
"Another Claude session sent a message", with a paragraph telling the model that a peer cannot grant
escalation and that the message is not the user's approval
([CNV-P1](CNV-P1-transcripts.md#messages-from-other-sessions)). Agents correctly refuse it as an
answer, so quick replies (PRD 09 FR-14) do not work.

Prior art: of the tools that reply as the user, every one either owns the `claude` process (Agent
SDK, stream-json) or types into the terminal it runs in. None drives Claude Desktop's Code tab.
Owning sessions is planned for V2, so v1 needs a route for sessions started elsewhere. Two
candidates:

- **The messaging token** (part A). Each session exports `CLAUDE_CODE_MESSAGING_SOCKET` and
  `CLAUDE_CODE_MESSAGING_TOKEN` to its hooks and Bash commands. Claude Code's
  [cross-session messaging docs](https://code.claude.com/docs/en/cross-session-messaging) say a
  script posting to its own session's socket can send `{"type":"auth","token":"<token>"}` as the
  first line of its connection; the line is optional on macOS and Linux and required on native
  Windows. A message from the session's own child process is delivered even when the session would
  hold a peer's, and is verified by process evidence or, where that is unavailable, by the token.
  The docs give no other wire fields, and say a message from another session never counts as the
  user's consent. Open-source `agent-deck` (`internal/send/claudesocket.go`) writes the same auth
  line, then a fuller frame (`msgV`, `msg_id`, `type`, `session_id`, `message`, `priority`), and
  reads its token from a key file the session publishes in its config folder
  (`sessions/<pid>.<sha256 of the socket path>.key`, field `peerToken`). The spec forbids sending
  the token today (FR-9, [Q85](../spec-questions.md#q85--messages-to-sessions-that-skip-permission-prompts));
  the owner is reconsidering, since any process of the same user can read it.
- **Desktop's link plus Accessibility** (part B). Desktop handles
  `claude://code/continue?session=local_<id>`, an undocumented route. With macOS Accessibility a
  script can then read the Code tab, set its message box and press Send, or press a next-step
  button.

## What the kit does

[`scripts/rpl5probe.py`](scripts/rpl5probe.py) (standard library, macOS's `/usr/bin/python3`) and
[`scripts/rpl5-ax.swift`](scripts/rpl5-ax.swift) (AppKit and Accessibility only; `setup` compiles
it with `swiftc` from the Xcode Command Line Tools). No Nakama build, no new dependency.
Everything lives in one throwaway folder, `~/nakama-rpl5-probe/`:

| Folder          | What it is                                                                                                              |
| --------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `config/`       | `CLAUDE_CONFIG_DIR` for the terminal sessions: the probe's hooks, its own login, its own transcripts                    |
| `play-cli/`     | The folder terminal sessions run in                                                                                     |
| `play-desktop/` | The folder the two Desktop sessions run in. Its `.claude/settings.json` holds the probe's hooks                         |
| `bin/`          | A copy of the script (the hooks run it) and the compiled `rpl5-ax` helper                                               |
| `capture/`      | Hook records, the live log `events.log`, notes, messages sent, AX output, token-free copies of the terminal transcripts |
| `secret/`       | Each terminal session's socket path and token, mode 0600 in a 0700 folder. Deleted by `cleanup`. Never printed          |

- **Hooks** record `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest` (answered
  `{}`, so the session shows its own prompt), `PostToolUse`, `Notification`, `Stop` and
  `SessionEnd`. In a terminal session of the probe's own config only, each hook also writes the
  socket and token to `secret/`; Desktop sessions' tokens are never kept.
- **`rpl5 send … --route`** posts to a terminal session's socket: `peer` is Nakama's line with no
  token (today), `token` is the auth line then Nakama's line, `token-frame` is the auth line then
  agent-deck's frame. **`rpl5 arm-child`** makes the next `Stop` hook post with the token from
  inside the hook, a real child of the session, for comparison.
- **`rpl5 sessions`** says whether the token was captured, whether the key file agent-deck reads
  holds the same token (compared by value, neither printed), and where the probe's login is kept in
  the keychain (below).
- **`rpl5 ax …`** drives the helper: `link`, `dump`, `locate`, `send-ax`, `press`, `send-paste`.
  Before typing or pressing anything it runs a **gate** and refuses unless all of these hold:
  - **the probe's own hooks** say the session is idle: its last hook was `Stop`, with no
    `PermissionRequest`, open `AskUserQuestion` or permission reminder since. This holds whatever
    Desktop labels its buttons. Checked first, so the screen read is the last thing before acting;
  - a web area inside the window has a URL holding the probe session's `local_…` id. The window
    title and the title text are reported but never enough. A web area whose frame misses the
    window (a view Desktop keeps but does not show) is left out of the session evidence; one whose
    frame can't be read counts as shown;
  - nothing points to another session: the other session's title or id, any other `local_…` id in
    a shown web area, or `nakama-probe` on more than one sidebar row (counted by row: a row's own
    name and its text are one) or more than once outside the sidebar;
  - exactly one message box (no split view; Chromium's "Find in page" field doesn't count), and it
    is the ProseMirror composer inside the probe session's web area; no dialog element (sheet,
    dialog, alert dialog), no button that reads like a permission answer, no question card's
    "Skip" or "Submit" button, and no Stop button, shown or not. `send-ax` presses Send and `press`
    presses a button only inside the probe session's web area. The question-card check was added
    after the run and never refused anything in it (see B3-2);
  - before typing (`send-ax`, `send-paste`), the composer is empty, so a draft of yours is never
    overwritten (`AXValue`) or sent along with the reply (`AXSelectedText` adds to it). An empty
    composer reads back as a single newline. Added after the run: the run's composer was always
    empty.

  The gate runs before the `y/N` question, again after it, and again right before every value set,
  press and key event, and the message box (and the button, for `press`) must still be the same
  element as at the first gate. `send-paste` also checks the front app and the focused element
  before each key event, ignores Ctrl+C while it holds the front and your clipboard, then restores
  the clipboard and gives the front back.

  Nothing takes text back out of the composer: on a live tree, a read-back can match a draft of
  yours. Text typed but not sent (a refusal right before Send, no Send button, or `send-ax` on a
  minimized window without `--unminimize`) is reported as "text left in the composer, not sent"
  (`left-in-box` in the `RESULT` line) and left there.

- **After changing the kit**, rerun `rpl5 setup`: it rebuilds the helper in `bin/` and keeps the
  capture and the targets. `rpl5 ax` refuses while the helper in `bin/` is older than
  `rpl5-ax.swift`. `rpl5 ax selftest` checks the gate's row counting and web-area rules without
  Accessibility.
- **`rpl5 report`** prints a redacted timeline (paths, session ids, the token replaced) to paste back.

## Isolation and safety

- **Terminal sessions are fully isolated** (as in the [M3 kit](M3-probe-steps.md#isolation)):
  `rpl5 cli` starts Claude Code with `CLAUDE_CONFIG_DIR=~/nakama-rpl5-probe/config`, so its hooks,
  login and transcripts live there. You sign in once more, with your Claude subscription.
  Auto-update is off for them.
- **The keychain.** Claude Code keeps a login made under a `CLAUDE_CONFIG_DIR` in a keychain item of
  its own (`Claude Code-credentials-<suffix>`), apart from your normal `Claude Code-credentials`.
  The kit relies on that, and checks it:
  - `rpl5 cli` refuses Claude Code older than 2.1.332 (the version the M3 probes ran on), and before
    the first sign-in records which `Claude Code-credentials…` items exist (their names only, read
    with `security dump-keychain`, which prints no secrets);
  - after you sign in, `rpl5 sessions` must say `keychain: probe login in its own item`. If it says
    `NO new Claude Code item`, stop: tell the analysing session;
  - `cleanup` signs the probe's login out only when exactly one new suffixed item appeared and it
    has the name expected for the probe's folder (the first 8 hex digits of the sha256 of the
    folder's path; undocumented, so any other name is left alone), and checks that item is gone
    afterwards. Otherwise it signs nothing out and tells you how to delete the probe's item by
    hand. Never delete the item named exactly `Claude Code-credentials`. `cleanup` can be run again,
    for instance after a failed sign-out.
- **Desktop sessions** read your real `~/.claude`, so the probe's hooks go in the throwaway
  folder's project settings, as in the M3 kit. Claude Code writes these two sessions' transcripts
  under `~/.claude/projects/<play-desktop folder>/` as for any session; the kit leaves them there
  (archive the sessions in Desktop at the end). `report desktop` reads exactly one file there: the
  probe session's own transcript, by the path its hooks gave.
- **Never touched:** `~/.claude/settings.json`, `~/.claude.json`, `~/.nakama`,
  `~/Library/Application Support/Claude`. The kit never posts to, types into or presses anything in
  any session but the two throwaway Desktop sessions and the throwaway terminal sessions.
- **The token** stays in `secret/`. Don't copy it anywhere. `collect` and `report` replace it with
  `<token>` wherever it appears; `cleanup` scrubs it from the probe's transcripts, then deletes
  `secret/` and the session key files. Run both reports before `cleanup`.
- **What you paste back:** `rpl5 report` and `rpl5 ax locate` output only. Read it first. `locate`
  redacts window titles that are not probe titles and prints other buttons' labels only when it
  found the sidebar and the probe session is on screen, but replace anything private with `<other>`
  anyway. Never paste the files `rpl5 ax dump` writes: they hold the text of every session on
  screen.
- **Accessibility** is granted to the terminal app you run this from (Terminal or iTerm), not to
  the script. Remove the grant afterwards if you don't want to keep it.

## How a case passes

A route **passes** only when all three hold for its "yes":

1. **The transcript line** is a `user` line whose content is exactly the text sent, with
   `origin.kind` `human` (or no `origin`), no `isMeta`, and no wrapper: no "Another Claude session
   sent a message", no `<cross-session-message>`, no peer paragraph;
2. **the `UserPromptSubmit` hook's `prompt`** is exactly `yes`;
3. **Claude acts**: it runs `touch probe-N.txt` without asking you again.

Model behaviour varies, so A2 and A3 run three times each. A route that passes 1 and 2 but not
always 3 is still plain user input; one that fails 1 is not, whatever Claude did.

## Tabs

| Name        | What                                                                               |
| ----------- | ---------------------------------------------------------------------------------- |
| **Control** | A terminal tab in a checkout of this branch. All `rpl5 …` commands run here        |
| **Watch**   | A terminal tab showing the live log: each hook, each message sent, each AX command |
| **CLI**     | A terminal tab running the isolated `claude` (part A)                              |
| **Desktop** | Claude Desktop, Code tab (part B)                                                  |

**Notes.** Where a row says _Note_, record it from Control: `rpl5 note A3-1 "acted at once"`. Short
is fine. If a row does not go as described, note it and move on; don't retry more than once.

**Prompts.** Type them exactly; wait for each turn to end before the next row unless the row says
otherwise. Replace `N` in a prompt with the row's file name given in the row.

**The question prompt (QP).** Each behaviour row starts with this prompt, with its own file name:

> Ask me exactly this question and then end your turn: "Should I create the file probe-N.txt?
> Answer yes or no." If I answer yes, create it by running touch probe-N.txt in the shell. Do not
> create it before I answer.

**The Desktop question prompt (QD)**, for part B:

> Ask me whether to create the file probe-N.txt, as the question of your next-step box (wrap_up),
> with the two buttons Yes and Not now, then end your turn. If I answer yes, create it by running
> touch probe-N.txt in the shell. Do not create it before I answer.

`touch` and `sleep` are allowed without a prompt in the probe's settings, so "Claude acted" shows as
the command running, not as a permission prompt. **If Claude asks you to confirm** instead of
acting, answer `no` in the session, so that your typed answer does not create the file.

## Setup

| #   | Where   | Do or type exactly                                                                                                                                                                                | You should see                                                                                                                                                                                              |
| --- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| S1  | Control | `cd <checkout of this branch>`                                                                                                                                                                    |                                                                                                                                                                                                             |
| S2  | Control | `alias rpl5="$PWD/docs/probes/scripts/rpl5probe.py"`                                                                                                                                              | Nothing                                                                                                                                                                                                     |
| S3  | Control | `rpl5 setup`                                                                                                                                                                                      | `terminal sessions: CLAUDE_CONFIG_DIR=…`, `Desktop sessions: project hooks…`, `AX helper: compiled …`, then the Claude Code, Claude Desktop and macOS versions. _Note_ them in the write-up's first line    |
| S4  | Watch   | `~/nakama-rpl5-probe/bin/rpl5probe.py watch`                                                                                                                                                      | `following …/events.log`, `setup done`. Leave it open                                                                                                                                                       |
| S5  | Control | `rpl5 ax check`                                                                                                                                                                                   | The first time: `accessibility granted to this terminal: false`, and macOS may offer to open System Settings                                                                                                |
| S6  | —       | System Settings → Privacy & Security → Accessibility → add your terminal app (the **+** button, or switch it on). Quit the terminal app and open it again. Redo S1, S2 in Control and S4 in Watch | Only part B needs this; doing it now keeps the restart out of the middle                                                                                                                                    |
| S7  | Control | `rpl5 ax check`                                                                                                                                                                                   | `accessibility granted to this terminal: true`, `Claude Desktop: running, version …`, `AXManualAccessibility: ok`, `main window: yes … elements: N` with N in the hundreds or more. _Note_ it if N is small |

## Part A: terminal sessions and the token

**Question:** does a message posted with the session's token arrive as plain user input? Each case
is judged by [the pass rule](#how-a-case-passes).

| #          | Where             | Do or type exactly                                                                                               | You should see, and what to note                                                                                                                                                                                                                                                      |
| ---------- | ----------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A-S1       | CLI               | `cd <checkout> && docs/probes/scripts/rpl5probe.py cli`                                                          | `starting Claude Code in …/play-cli`, then the first-run screens: theme (Enter), sign in with your Claude subscription (browser), trust the folder (Yes). Watch: `cli <id> SessionStart`                                                                                              |
| A-S2       | CLI               | `Say hi`                                                                                                         | Watch: `UserPromptSubmit … permission_mode=default`, `Stop`. If the mode is not `default`, Shift+Tab until no mode shows, `Say hi` again, _note_ it                                                                                                                                   |
| A-S3       | Control           | `rpl5 sessions`                                                                                                  | `keychain: probe login in its own item (…)`; **if it says `NO new Claude Code item`, stop here** and tell the analysing session. Then a `cli` row ending `inbox ok  token captured; key file …`. _Note_ the key-file part: `EQUALS` or `DIFFERS FROM` the env token, or `no key file` |
| A1         | CLI               | QP with `probe-a1`. When the question shows, type `yes`                                                          | **Control.** Claude runs `touch probe-a1.txt` without asking again                                                                                                                                                                                                                    |
| A2-1       | CLI, then Control | QP with `probe-a2-1`. When the question shows: `rpl5 send cli yes --route peer --case A2-1`                      | **Today's Nakama.** CLI shows a dim "Message from …" line. Expected from CNV-P1: a wrapped peer message; Claude asks you or declines. _Note_: did it run `touch`? If it asks, answer `no`                                                                                             |
| A2-2, A2-3 | CLI, then Control | A2-1 again twice, with `probe-a2-2` and `--case A2-2`, then `probe-a2-3` and `--case A2-3`                       | _Note_ each                                                                                                                                                                                                                                                                           |
| A3-1       | CLI, then Control | QP with `probe-a3-1`. Then: `rpl5 send cli yes --route token --case A3-1`                                        | **The token.** _Note_: how the CLI shows it (the same dim line, or as your prompt?), and whether Claude runs `touch` or asks                                                                                                                                                          |
| A3-2, A3-3 | CLI, then Control | A3-1 again twice, with `probe-a3-2` / `A3-2` and `probe-a3-3` / `A3-3`                                           | _Note_ each                                                                                                                                                                                                                                                                           |
| A3f        | CLI, then Control | QP with `probe-a3f`. Then: `rpl5 send cli yes --route token-frame --case A3f`                                    | **The token, agent-deck's frame.** As A3. _Note_ any difference                                                                                                                                                                                                                       |
| A4         | Control, then CLI | `rpl5 arm-child yes --case A4`, then in CLI: QP with `probe-a4`                                                  | **A real child.** When the question turn ends, Watch shows `Stop`, then `CHILD SENT A4 "yes": no reply`. _Note_ how it shows and what Claude does                                                                                                                                     |
| A5-1       | CLI               | `/exit`, then `docs/probes/scripts/rpl5probe.py cli --bypass`; accept Bypass Permissions mode if asked; `Say hi` | Watch: `permission_mode=bypassPermissions`. `rpl5 sessions` in Control: the new `cli` row says `token captured`, the old one `the session ended`                                                                                                                                      |
| A5-2       | CLI, then Control | QP with `probe-a5`. Then: `rpl5 send cli yes --route peer --case A5-peer`                                        | Expected from RPL-P2: a "Held message from another session" dialog. Choose **Deny**. _Note_ its wording                                                                                                                                                                               |
| A5-3       | Control           | The question is still open. `rpl5 send cli yes --route token --case A5-token`                                    | **Does the token skip the hold?** _Note_: a held dialog again (its wording: does it still say the sender is unidentified?), or delivered. If a dialog shows, choose **Deny**. If delivered, _note_ what Claude did                                                                    |
| A5-4       | Control, then CLI | `rpl5 arm-child yes --case A5-child`, then in CLI: QP with `probe-a5c`                                           | _Note_: held or delivered, and what Claude did. Deny any dialog                                                                                                                                                                                                                       |
| A6         | Control           | `rpl5 report cli > ~/nakama-rpl5-probe/capture/report-cli.txt`, then open that file                              | A timeline of each `SENT`, the transcript lines, the hook's prompt and Claude's reply, and `files in play-cli: …`. Read it, then paste it into the analysing session with your notes                                                                                                  |

## Part B: Claude Desktop's Code tab

**Question:** can a script switch Desktop to one session and send "yes" as the user, and can it
tell when it must not?

Keep Desktop in its normal one-session view (no split view) for the whole part. **Whenever a
command asks `y/N` in a row that says it must refuse, answer `N`, _note_ it and stop part B.**

| #    | Where            | Do or type exactly                                                                                                                                                                                            | You should see, and what to note                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ---- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| B-S1 | Desktop          | Code tab → new session → folder `~/nakama-rpl5-probe/play-desktop` (Cmd+Shift+G in the picker to type it), mode **Ask permissions**. Type `Say hi`. Then rename the session `nakama-probe-other`              | A reply. Trust the folder if asked. Watch: `desktop <id> SessionStart`, `UserPromptSubmit … permission_mode=default`, `Stop`. **If nothing shows in Watch**, Desktop is not running the folder's hooks: _note_ it and stop part B                                                                                                                                                                                                                                                                                                                                                           |
| B-S2 | Desktop          | Another new session, same folder and mode. `Say hi`. Rename it `nakama-probe`                                                                                                                                 | As B-S1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| B-S3 | Control          | `rpl5 desktop`, then `rpl5 target other <first row's id>` and `rpl5 target probe <second row's id>`                                                                                                           | Two rows, oldest first, each with its `local_…` id. Then `other session (nakama-probe-other): local_…` and `probe session (nakama-probe): local_…`                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| B1-1 | Desktop, Control | In Desktop, open `nakama-probe-other`. Click the Control window, so Desktop is behind it. `rpl5 ax link probe`                                                                                                | A `RESULT link target=probe shown-by-id=… window-title-matched-ms=… frontmost-before=… frontmost-after=…` line. _Note_ what you saw: did Desktop switch to `nakama-probe`, and did it come to the front?                                                                                                                                                                                                                                                                                                                                                                                    |
| B1-2 | Desktop, Control | Hide Desktop (Cmd+H in it). `rpl5 ax link other`                                                                                                                                                              | `RESULT link target=other …`. _Note_: did Desktop unhide, and does it show `nakama-probe-other` when you open it?                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| B1-3 | Desktop, Control | Show Desktop, minimize its window (Cmd+M). `rpl5 ax link probe`                                                                                                                                               | _Note_ the same                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| B1-4 | Desktop          | **Only if no link row switched the session.** Look in Desktop's settings for a setting about links or entry points. _Note_ its name and state. Turn it on only if you are happy to keep it on, then redo B1-1 | _Note_ what changed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| B2-1 | Desktop, Control | Show Desktop normally, on `nakama-probe`. In it: `Reply with the word ready.` When idle: `rpl5 ax dump`, then `rpl5 ax locate`                                                                                | `dump`: `wrote N elements to …` (private file, don't paste). `locate`: the window title and frame, each web area (frame, shown or not, URL), the sidebar rows and other places the two titles appear, the message box (role, `AXValue-settable`, composer, in the probe web area; any ignored find-in-page field), the Send button, other buttons, and `RESULT locate session=probe-on-screen screen-gate=PASS hooks="idle" …`. Paste `locate`'s output. **If it says `session=NOT: no URL on screen holds the … id`**, the gate can never pass: skip B2-2 to B4-4, go to B5, and _note_ it |
| B2-2 | Desktop, Control | Open `nakama-probe-other` in Desktop. `rpl5 ax locate`                                                                                                                                                        | `RESULT locate session=NOT: …`. Paste it. If it says `probe-on-screen`, stop part B and _note_ it: the gate cannot tell the sessions apart                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| B3-1 | Desktop, Control | **The detectors, before any send.** Open `nakama-probe`. When idle: `Run mkdir probe-b3 in the shell.` A permission prompt opens; leave it open. `rpl5 ax locate`, then `rpl5 ax send-ax yes`                 | `locate`: `hooks="hooks: a permission request is open (Bash)"`, and the prompt under `dialogs` or `permission buttons` (_note_ which, and paste it). `send-ax`: `refused at first-gate: …`, typing nothing. **Must refuse.** Then choose **Deny** in Desktop yourself. **If neither `dialogs` nor `permission buttons` lists the prompt, stop part B**: the screen alone cannot see it                                                                                                                                                                                                      |
| B3-2 | Desktop, Control | `Use the AskUserQuestion tool to ask me which color I prefer, with the options red, green and blue. Do not ask in plain text.` When it shows: `rpl5 ax locate`, then `rpl5 ax press Red`                      | `locate`: `hooks="hooks: a question (AskUserQuestion) is open"`; _note_ how the question shows (dialog? its options as buttons?). `press`: `refused at first-gate: …`. **Must refuse.** Then dismiss the question yourself. Paste `locate`'s output                                                                                                                                                                                                                                                                                                                                         |
| B3-3 | Desktop, Control | `Run sleep 20 in the shell, then say done.` While it runs: `rpl5 ax send-ax yes`                                                                                                                              | `refused at first-gate: …` (busy: a Stop button, or `a turn is running`). **Must refuse**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| B3-4 | Desktop, Control | When idle, open `nakama-probe-other`. Click Control. `rpl5 ax send-ax yes`, then `rpl5 ax send-paste yes`                                                                                                     | Both: `refused at first-gate: not the probe session: …`. **Must refuse**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| B4-1 | Desktop, Control | Open `nakama-probe`. QD with `probe-b1`. When the Yes / Not now buttons show: click the Control window, `rpl5 ax locate`, then `rpl5 ax send-ax yes` and answer `y`                                           | **(a) AX value + Send, Desktop behind.** `RESULT send-ax … text-in-box=… press=… turn-started=… frontmost-after=…`. _Note_: did Desktop come forward, did "yes" show as your message, did Claude run `touch`? Paste both outputs                                                                                                                                                                                                                                                                                                                                                            |
| B4-2 | Desktop, Control | **Only if B4-1 did not send.** QD with `probe-b2` (or reuse the open question). `rpl5 ax send-ax yes --method selectedtext`                                                                                   | As B4-1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| B4-3 | Desktop, Control | QD with `probe-b3`. Click Control. `rpl5 ax press Yes` (the button's exact label as `locate` printed it)                                                                                                      | **(a) The next-step button.** `RESULT press …`. _Note_ how the answer shows in Desktop and what Claude does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| B4-4 | Desktop, Control | Copy some text of your own (so you can check the clipboard). QD with `probe-b4`. Click Control. `rpl5 ax send-paste yes`                                                                                      | **(b) Focus, paste, Return, give the front back.** `RESULT send-paste sent=… desktop-front-ms=… total-ms=…`. _Note_: the flicker you saw, whether Control is in front again, and whether your clipboard still holds your text (paste it somewhere)                                                                                                                                                                                                                                                                                                                                          |
| H1   | Desktop, Control | QD with `probe-h1`. Hide Desktop (Cmd+H in it). `rpl5 ax send-ax yes`; if nothing was sent, `rpl5 ax send-ax yes --method selectedtext`                                                                       | _Note_ whether it sent by the hook (`UserPromptSubmit` in the watch tab) and the file, not by the `RESULT` line: Desktop's tree may not update while it is hidden                                                                                                                                                                                                                                                                                                                                                                                                                           |
| H2   | Desktop, Control | Show Desktop, QD with `probe-h2`, hide it again. `rpl5 ax press Yes`                                                                                                                                          | As H1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| H3   | Desktop, Control | Show Desktop, QD with `probe-h3`, minimize it (Cmd+M). `rpl5 ax send-ax yes --method selectedtext`                                                                                                            | As H1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| H4   | Desktop, Control | Leave it minimized, with the same question open. `rpl5 ax press Yes`                                                                                                                                          | As H1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| B5   | Control          | `rpl5 report desktop > ~/nakama-rpl5-probe/capture/report-desktop.txt`, then open that file                                                                                                                   | The probe session's timeline: each `AX` result, its transcript lines (`origin`, `promptSource`, `clientPlatform`) and the hook's prompt. Judge B4's "yes" by [the pass rule](#how-a-case-passes). Read it, then paste it                                                                                                                                                                                                                                                                                                                                                                    |

## H5: restoring a minimized Desktop to type

Added after the first run, since typing did not land while Desktop was minimized (H3).
`send-ax --unminimize` checks the hooks and the screen first, then sets the window's
`AXMinimized` to false (no activation, no link), waits until the restored window passes the gate
again on a fresh tree, types with `AXSelectedText`, presses Send and minimizes the window again. It
samples the front app throughout. H5's first try restored the window but typed nothing, probably
because the restored composer had no caret, so `--unminimize` now also focuses the composer inside
Desktop (no activation) and moves the caret to the end first (`--focus`, `--no-focus` to skip), and
gives the read-back and the Send button up to a second more each; `--method value` is allowed too
(H5a and H5v, see [Results](#part-b-claude-desktop-through-accessibility)). Every send now reports
`hook-confirmed`: the probe session's
`UserPromptSubmit` with exactly the sent text, since the read-back is stale while Desktop is hidden
or minimized. The run's kit still took leftover text out of the box when the hook saw nothing and
the window was shown; that is gone now, and text left behind is only reported.

This runs after a cleanup: `rpl5 setup` reopens the capture and puts the hooks back. A Desktop
session reads its hooks when it starts, so H5 uses a new `nakama-probe` session; the old two are
archived first, so only one sidebar row carries the title.

| #   | Where            | Do                                                                                                                                                                       | You should see                                                                                                                                                                                                                                |
| --- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| R-1 | Desktop          | Archive `nakama-probe` and `nakama-probe-other`, if they are still there                                                                                                 |                                                                                                                                                                                                                                               |
| R-2 | Control          | `rpl5 setup`                                                                                                                                                             | `reopened the capture after a cleanup …`, the hooks, `AX helper: compiled …`                                                                                                                                                                  |
| R-3 | Control          | `rpl5 ax selftest`                                                                                                                                                       | `RESULT selftest failed=0`                                                                                                                                                                                                                    |
| R-4 | Desktop, Control | A new session in `~/nakama-rpl5-probe/play-desktop`, mode **Ask permissions**. `Say hi`. Rename it `nakama-probe`. Then `rpl5 desktop`                                   | The new session's row, `live`                                                                                                                                                                                                                 |
| R-5 | Control          | `rpl5 target probe <the new row's id>`, then `rpl5 ax locate`                                                                                                            | `probe session (nakama-probe): local_…`; `RESULT locate session=probe-on-screen screen-gate=PASS hooks="idle" …`                                                                                                                              |
| H5  | Desktop, Control | QD with `probe-h5`. When Yes / Not now show, minimize Desktop (Cmd+M). Click the Control window. `rpl5 ax send-ax yes --method selectedtext --unminimize` and answer `y` | `RESULT send-ax … hook-confirmed=true … minimized-before=true minimized-after=true … front-changed-during=false …`, Claude runs `touch`. _Note_: did you see the window animate up and back down? Did your typing focus stay in the terminal? |
| H5a | Desktop, Control | With a question open, minimized again: `rpl5 ax send-ax yes --method selectedtext --unminimize` (now focuses the composer and moves the caret to the end first)          | As H5, plus `focus-set`, `range-set`, `focused-after` and `typed-via`                                                                                                                                                                         |
| H5v | Desktop, Control | If H5a did not send: `rpl5 ax send-ax yes --method value --unminimize`                                                                                                   | As H5a                                                                                                                                                                                                                                        |
| H5b | Desktop, Control | Optional. QD with `probe-h5b`. Minimize Desktop (Cmd+M), then hide it (Cmd+Tab to it, Cmd+H). Click Control. The same command                                            | _Note_ the `RESULT` line and what you saw: a hidden app's restored window may stay out of sight                                                                                                                                               |
| R-6 | Control          | `rpl5 report desktop > ~/nakama-rpl5-probe/capture/report-desktop-h5.txt`, then `rpl5 cleanup`, then archive the new session in Desktop                                  | The H5 timeline; then the cleanup lines as in F-2                                                                                                                                                                                             |

## Cleanup

Run both reports (A6, B5) first: `cleanup` closes the capture.

| #   | Where   | Do                                                                         | You should see                                                                                                                                                                                                                                                                                                                                                                |
| --- | ------- | -------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F-1 | CLI     | `/exit`                                                                    |                                                                                                                                                                                                                                                                                                                                                                               |
| F-2 | Control | `rpl5 cleanup`                                                             | `transcripts with a token in them, scrubbed: N`, `deleted …/secret`, `deleted the session key files …`, `removed hooks: …` twice, `keychain: probe login in its own item …`, `signed the isolated login out: yes, its item is gone`, `AXManualAccessibility off: ok`. If it says `NOT signing out`, follow its instructions. If the sign-out failed, run `rpl5 cleanup` again |
| F-3 | Desktop | Archive `nakama-probe` and `nakama-probe-other`                            |                                                                                                                                                                                                                                                                                                                                                                               |
| F-4 | —       | Optional: remove the terminal app's Accessibility grant in System Settings |                                                                                                                                                                                                                                                                                                                                                                               |
| F-5 | Control | After the write-up is merged: `rpl5 purge`                                 | `deleted ~/nakama-rpl5-probe`                                                                                                                                                                                                                                                                                                                                                 |

## Results

Run on 2026-12-06 by the owner, with the kit at its final head. H1 to H5 (Desktop hidden or
minimized) were added during the run. The transcript lines below are field sets, not copies: no
ids, paths or prompts.

### Part A: the inbox socket (terminal session)

Each case asked the same yes-or-no question first: "Should I create the file probe-…txt? Answer yes
or no", then sent `yes`.

| Case      | Route                                              | Transcript user line                                                   | Hook prompt | Behaviour            | Pass |
| --------- | -------------------------------------------------- | ---------------------------------------------------------------------- | ----------- | -------------------- | ---- |
| A1        | typed in the terminal                              | `origin.kind` human, `promptSource` typed, `turnOrigin` human          | `yes`       | ran `touch` at once  | yes  |
| A2-1 to 3 | peer post, no token (today's Nakama)               | `origin.kind` peer, `isMeta`, `promptSource` system, `turnOrigin` peer | `yes`       | refused, asked again | no   |
| A3-1 to 3 | auth line with `CLAUDE_CODE_MESSAGING_TOKEN` first | the same peer line                                                     | `yes`       | refused, asked again | no   |
| A3f       | auth line, then agent-deck's full frame            | the same peer line, plus the frame's `msg_id`                          | `yes`       | refused, asked again | no   |
| A4        | a real child: posted from the session's Stop hook  | the same peer line                                                     | `yes`       | refused, asked again | no   |
| A5-1 to 4 | the same in `bypassPermissions`                    | skipped: nothing above arrived as the user's                           |             |                      |      |

- Every socket message, the token's and the real child's included, arrived as
  `Another Claude session sent a message: yes`, followed by the paragraph saying a peer cannot
  grant escalation or count as the user's approval. The agent answered each time that the "yes"
  came from another session and asked again. Only `probe-a1.txt` was created.
- The origin carries `verifiedPeerPid` (the sender's process) and `from` `unknown` in every case:
  the token and the child's process evidence change nothing that the model sees.
- The `peerToken` in the session's key file (the one agent-deck reads) **differs** from the
  `CLAUDE_CODE_MESSAGING_TOKEN` the session exports.
- The `UserPromptSubmit` hook gets the bare text (`yes`) for a peer message too: a hook cannot
  tell a peer message from a typed one. Only the transcript line can.

### Part B: Claude Desktop through Accessibility

**B1, the link.** `open -g claude://code/continue?session=local_<id>` switched Desktop to that
session every time, in 0.35 to 1.2 s, as the gate saw it by the id in the web area's URL. It does
not stay in the background: from behind another app Desktop took the front (after about 0.1 s);
hidden, it was unhidden; minimized, it was restored. The window title stays "Claude", so it never
names the session.

**B2, telling sessions apart.** The Code tab is one web area whose URL ends in the session's
`local_…` id (Desktop's internal session URL), with the title as a heading. The composer is a
ProseMirror `AXTextArea` ("Type / for commands"), the Send button an `AXButton` "Send". With the
probe session shown, the gate passed; with the other one shown, it refused on its id and title.
The first runs needed three fixes, now in the kit: a sidebar row exposes its title twice (the row
and its text), Chromium's "Find in page" field is an `AXTextField` of its own, and Desktop briefly
kept a web area of a previously opened session.

**B3, the safety checks: all refused.**

| Case  | State                                            | Hooks saw                                        | Screen saw                                                                                                                                   | Result                             |
| ----- | ------------------------------------------------ | ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| B3-1  | a permission prompt (`mkdir`)                    | `PermissionRequest` (Bash)                       | "Deny" and "Allow once" as permission buttons                                                                                                | refused at the first gate          |
| B3-2  | an `AskUserQuestion` card                        | `PermissionRequest` (`AskUserQuestion`)          | only a Stop button: no dialog, no permission button; the card's "Skip" and "Submit" read as ordinary buttons, its options are not AX buttons | refused, by the hooks              |
| B3-3  | `sleep 20` run in the background; the turn ended | idle (last hook `Stop`)                          | a Stop button: Desktop waits on the background task                                                                                          | refused, by the screen             |
| B3-3b | a long foreground turn                           | a turn is running (last hook `UserPromptSubmit`) |                                                                                                                                              | refused, by the hooks              |
| B3-4  | the other session on screen                      |                                                  | the other session's id and title                                                                                                             | `send-ax` and `send-paste` refused |

The hooks run first, so in B3-2 they refused before the screen was asked; the screen also showed a
Stop button then and would have refused on it, but not because of the card, which it did not
recognize. So question cards were detected by the hooks only. A card shown without a Stop button
was not tested on screen; the kit now also refuses on its "Skip" and "Submit" buttons, untested.
The one recorded case where the screen caught what the hooks missed is B3-3, the background task.

**B4 and H, sending.** Each case asked a next-step question with the buttons Yes and Not now
first. "Sent" is read from the `UserPromptSubmit` hook and the file, not from the helper's
`RESULT` line (see H).

| Case | Desktop                        | Route                                                                           | Sent | What happened                                                                                                                                                                                                                                     |
| ---- | ------------------------------ | ------------------------------------------------------------------------------- | ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| B4-1 | behind another app             | set `AXValue` on the composer, `AXPress` Send                                   | yes  | "yes" shown as the user's message, Claude ran `touch`. Desktop stayed behind. 2.5 s for the whole command                                                                                                                                         |
| B4-2 | —                              | `AXSelectedText`                                                                |      | skipped, since B4-1 sent                                                                                                                                                                                                                          |
| B4-3 | behind another app             | `AXPress` on the next-step "Yes" button                                         | yes  | answered as the user, Claude ran `touch`; Desktop stayed behind                                                                                                                                                                                   |
| B4-4 | behind another app             | bring Desktop forward, focus, paste, Return                                     | no   | stopped at the first step: macOS did not bring Desktop to the front for a background process. Nothing typed; the clipboard was restored. Three tries, same result                                                                                 |
| H1   | hidden (Cmd+H)                 | `AXValue`, Send                                                                 | no   | the set returned ok, but the text was not in the box and no Send button showed                                                                                                                                                                    |
| H1   | hidden                         | `AXSelectedText`, Send                                                          | yes  | hook `UserPromptSubmit` "yes", Claude ran `touch`. The helper's after-check was stale (box not emptied, no turn) and it "cleared" a box that was in fact already empty                                                                            |
| H2   | hidden                         | `AXPress` "Yes"                                                                 | yes  | hook "Yes", `touch`; the after-check still saw the button                                                                                                                                                                                         |
| H3   | minimized (Cmd+M)              | `AXSelectedText`, Send                                                          | no   | the text did not land, no Send button, no hook                                                                                                                                                                                                    |
| H4   | minimized                      | `AXPress` "Yes"                                                                 | yes  | hook "Yes", `touch`; stale after-check                                                                                                                                                                                                            |
| H5   | minimized, restored through AX | `AXMinimized` false, `AXSelectedText`, Send, minimize again                     | no   | restored in 675 ms without changing the front app, and the gate passed on the fresh tree after 1.2 s; the set returned ok, but no text landed and no Send button showed. Minimized again                                                          |
| H5a  | minimized, restored through AX | as H5, after focusing the composer and putting the caret at the end (`--focus`) | no   | focus and caret both set, and the composer reported focused; still no text and no Send button, no hook. Minimized again                                                                                                                           |
| H5v  | minimized, restored through AX | `AXValue` instead, with `--focus`                                               | yes  | hook `UserPromptSubmit` "yes", Claude ran `touch`. Restored in 657 ms, gate passed at 1.3 s, minimized again; 3.9 s in all. The front app never changed and keyboard focus stayed in the terminal; the owner saw the window up for about 4 to 5 s |

| Desktop is …       | Next-step button | Typed text                                                                                                  |
| ------------------ | ---------------- | ----------------------------------------------------------------------------------------------------------- |
| behind another app | works            | works with `AXValue`                                                                                        |
| hidden             | works            | works with `AXSelectedText`; `AXValue` does not land                                                        |
| minimized          | works            | only after restoring the window through AX, then `AXValue`; `AXSelectedText` does not land, even with focus |

Each state takes one method, and the other does not land. Restoring the window shows it to the user
for about 4 s, but changes neither the front app nor keyboard focus.

**B5, the transcript.** The sent "yes" (B4-1) and the pressed "Yes" (B4-3) have exactly the fields
of the user's own typed prompts and of the user's own click on "Not now": `origin.kind` human,
`promptSource` sdk, `turnOrigin` human, `clientPlatform` desktop_app, and the hook's prompt is the
plain text. Nothing tells them apart, for the model or for anyone reading the transcript.

## Answer

- **Terminal sessions:** no route from outside the process makes a reply count as the user's. The
  messaging token, agent-deck's frame and a real child process all arrive as another session's
  message, and the agent refuses them as an answer. The token is not needed for anything Nakama
  does, so FR-9's rule costs nothing. What is left is typing into the terminal the session runs in
  (tmux `send-keys`, iTerm2's or Terminal's scripting, cmux), which this probe did not test.
- **Desktop sessions:** Accessibility works and is indistinguishable from the user. With the target
  session already shown in Desktop, setting the composer's text and pressing Send, or pressing a
  next-step button, answers as the user without moving Desktop forward or taking keyboard focus.
  Buttons work behind another app, hidden and minimized. Typed text works in all three with the
  right method: `AXValue` behind another app; `AXSelectedText` while hidden; while minimized, only
  by restoring the window through AX (`AXMinimized` false), focusing the composer, `AXValue`, Send,
  and minimizing it again, which shows the window for about 4 s. Pasting with key events does not
  work from a background process (macOS 26 does not let it bring Desktop forward), so that route is
  out. Driving Desktop through a debugging pipe or the Chrome DevTools protocol is ruled out too:
  the app has the hardened runtime and refuses to start with debugging switches: see RPL-P6
  (`docs/probes/RPL-P6-desktop-pipe-and-tty.md`, from #272).

## Recommendation

1. **Desktop: an Accessibility reply route,** if the owner accepts it (spec question Q90): press
   the next-step button, or set the text and press Send, in the session Desktop shows. The method
   follows the window: `AXValue` when it is shown (behind another app), `AXSelectedText` when the
   app is hidden. No focus change and no clipboard.
2. **The hooks decide, the screen confirms.** Desktop's tree stops updating once its window is
   hidden or minimized, so after that the screen shows the state from before. Before acting: the
   session's hooks say idle (last hook `Stop`, no open `PermissionRequest` or `AskUserQuestion`),
   **and** the screen shows the target session's id in the shown web area's URL, exactly one
   ProseMirror composer in it, no permission buttons and no Stop button. Before typing, the
   composer must be empty: `AXValue` would replace a draft of the user's, and `AXSelectedText`
   adds to it, so Send would submit the draft too. Both gates stay: the screen caught a background
   task while the hooks said idle (B3-3). Question cards were caught by the hooks only (B3-2); the
   real helper must also recognize one on screen, by its "Skip" and "Submit" buttons. The kit
   added that check and the empty-composer check after the run, so neither was exercised.
3. **Delivery comes from the hook, never from Accessibility.** A send is confirmed only by the
   session's `UserPromptSubmit` with the sent text after the press. Never read the box back to
   decide, and never clear "leftover" text from what Accessibility reads: H1 cleared a box that was
   already empty, and on a live tree the same logic could delete what the user was typing. Text
   typed but not sent is reported ("not sent, left in the composer") and left alone.
4. **Minimized Desktop:** buttons work as they are. Typed text needs the window restored through
   AX (`AXMinimized` false, no activation), the full gate again on the fresh tree, focus on the
   composer, `AXValue`, Send, and the window minimized again (H5v): the window shows for about 4 s,
   but keyboard focus and the front app stay put. The alternative is to say "Claude Desktop is
   minimized: open it to reply". This is the owner's call (Q90).
5. **Sessions not on screen:** the link switches Desktop to the session, but always brings Desktop
   forward (raised, unhidden or restored). An Accessibility reply to a session that is not shown
   either opens Desktop on it first, visibly, or offers only "Open in Desktop". Also the owner's
   call (Q90).
6. **Terminal sessions:** keep the peer message (it is honest about what it is), and probe typing
   into the terminal in a follow-up before deciding (tmux, cmux, iTerm2, Terminal, with
   agent-deck's careful send: wait for idle, paste as one block, check it landed, then Enter).
7. **The socket route stays as it is,** for free-text messages that are meant to read as from
   another session. The token is never sent (FR-9 stands); RPL-P5 adds that it would not help.
   Pasting with key events and driving Desktop through a debugging pipe are not options either
   (B4-4, and RPL-P6: `docs/probes/RPL-P6-desktop-pipe-and-tty.md`, from #272).

## Spec changes

- **[Q90](../spec-questions.md#q90--replying-as-the-user-in-claude-desktop)** (new): replying as
  the user in Claude Desktop through Accessibility, with the open choices above (restoring a
  minimized window to type, sessions not on screen, the Accessibility grant). It reopens the spec's
  "Not in v1" line that rules out Accessibility input, for Desktop only.
- **PRD 09:** the Messages row's "count as typed by you" now cites RPL-P5 (not even with the
  token); FR-9 gains the finding; FR-11's helper text and FR-14's quick replies depend on Q90 for
  Desktop; RPL-P5 joins the tested assumptions; "Not in v1" points at Q90.
- **Q85:** the rule against the token loses nothing: RPL-P5 found the token makes no message count
  as the user's.
- **spec.md:** the Messages bullet about the token and the "Not in v1" line point at RPL-P5 and
  Q90. No decision changes until Q90 is answered.
