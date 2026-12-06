# RPL-P5: replying as the user

- **Date and versions:** not run yet. `rpl5 setup` prints macOS, Claude Code and Claude Desktop
  versions; copy them here.
- **Issue:** none yet.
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
    dialog, alert dialog), no button that reads like a permission answer, and no Stop button,
    shown or not. `send-ax` presses Send and `press` presses a button only inside the probe
    session's web area.

  The gate runs before the `y/N` question, again after it, and again right before every value set,
  press and key event, and the message box (and the button, for `press`) must still be the same
  element as at the first gate. `send-paste` also checks the front app and the focused element
  before each key event, ignores Ctrl+C while it holds the front and your clipboard, then restores
  the clipboard and gives the front back.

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
  - `cleanup` signs the probe's login out only when exactly one new suffixed item appeared, and
    checks that item is gone afterwards. Otherwise it signs nothing out and tells you how to delete
    the probe's item by hand. Never delete the item named exactly `Claude Code-credentials`.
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
| B5   | Control          | `rpl5 report desktop > ~/nakama-rpl5-probe/capture/report-desktop.txt`, then open that file                                                                                                                   | The probe session's timeline: each `AX` result, its transcript lines (`origin`, `promptSource`, `clientPlatform`) and the hook's prompt. Judge B4's "yes" by [the pass rule](#how-a-case-passes). Read it, then paste it                                                                                                                                                                                                                                                                                                                                                                    |

## Cleanup

Run both reports (A6, B5) first: `cleanup` closes the capture.

| #   | Where   | Do                                                                         | You should see                                                                                                                                                                                                                                                                                                              |
| --- | ------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F-1 | CLI     | `/exit`                                                                    |                                                                                                                                                                                                                                                                                                                             |
| F-2 | Control | `rpl5 cleanup`                                                             | `transcripts with a token in them, scrubbed: N`, `deleted …/secret`, `deleted the session key files …`, `removed hooks: …` twice, `keychain: probe login in its own item …`, `signed the isolated login out: yes, its item is gone`, `AXManualAccessibility off: ok`. If it says `NOT signing out`, follow its instructions |
| F-3 | Desktop | Archive `nakama-probe` and `nakama-probe-other`                            |                                                                                                                                                                                                                                                                                                                             |
| F-4 | —       | Optional: remove the terminal app's Accessibility grant in System Settings |                                                                                                                                                                                                                                                                                                                             |
| F-5 | Control | After the write-up is merged: `rpl5 purge`                                 | `deleted ~/nakama-rpl5-probe`                                                                                                                                                                                                                                                                                               |

## Results

Not run yet. The analysing session fills this in from the pasted reports and notes: one table per
part (case, transcript line, hook prompt, behaviour, pass or fail), then the answer, the
recommendation and the spec changes it implies (FR-9, Q85, PRD 09, and the spec's "Not in v1"
line that rules out Accessibility input).
