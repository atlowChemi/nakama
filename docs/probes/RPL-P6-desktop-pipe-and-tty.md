# RPL-P6: replying as the user through Desktop's debugging pipe or the terminal's input queue

> [!CAUTION]
>
> - **Never quit or relaunch Claude Desktop for this probe.** Desktop runs as a single instance:
>   quitting it to start it again with a switch ends every running Code-tab session, including the
>   session that walks you through these steps. Phase 0 (below) found that route 1 is closed
>   anyway, so no step quits or relaunches Desktop. The one optional Desktop step (D2) starts a
>   separate throwaway copy with its own profile. That copy exits at once and leaves your running
>   Desktop alone.
> - **Route 2 runs a script as root.** You type each `sudo` command yourself, in Control, and you
>   type your password only into sudo's own prompt. Nothing stores it. Root runs only a copy you
>   install with `sudo` into `/usr/local/libexec/nakama-rpl6/`, which no program running as you can
>   change. It refuses to run as root from anywhere else. Installing it trusts the script as it is
>   in your checkout at that moment, so read it first. Remove the copy at cleanup (F3) and finish
>   with `sudo -k`.

- **Date and versions:** 2026-12-06, macOS 26.4.1, Claude Code 2.1.332, Claude Desktop 18.35363.2.
- **Issue:** none.
- **Answer, short:** route 1 is closed: Desktop refuses to start with a debugging switch (read from
  its code, [Phase 0](#phase-0-claude-desktops-appasar-read-only); D2 not run). Route 2 works: `TIOCSTI` as root types
  into a terminal session exactly as the user would, in Terminal.app and in VS Code's terminal,
  with the window behind another app, hidden or minimized. Free text, a multi-line paste and an
  `AskUserQuestion` answer all landed, with no focus change or flicker, in about 200 ms. Without
  root macOS refuses it. Nakama would need a privileged helper for it, which is the owner's call.
  See [Results](#results).
- **Question:** RPL-P5 left two gaps. Desktop through Accessibility cannot type while the window is
  minimized. Terminal sessions have no route at all: the inbox socket always arrives as another
  session's message. RPL-P6 tests two more routes, in every window state:
  1. **Desktop through a private Chromium debugging pipe.** Start Desktop with
     `--remote-debugging-pipe`, so that only the probe holds the pipe (file descriptors 3 and 4, no
     TCP port). Then drive the Code tab's own page through the Chrome DevTools Protocol (CDP).
  2. **Terminal sessions through `TIOCSTI`.** Push the reply's bytes into the session's terminal
     input queue, as root, as if typed.

## Why

[RPL-P5](RPL-P5-reply-as-user.md) showed that only input that comes through the session's own
front end counts as the user's own. For a terminal session that is its terminal. For a Desktop
session it is the Code tab. Accessibility reaches the Code tab, but typing does not land while
Desktop is minimized, and the tree goes stale while it is hidden. A debugging pipe would read the
page's live state in every window state. It would also act through Desktop's own code, with no
window shown. A TCP debugging port was ruled out earlier: any local process could connect to it and
act in the signed-in claude.ai. A pipe held only by the probe has no such door.

For the terminal, `ioctl(fd, TIOCSTI, &byte)` puts one byte in a terminal's input queue. The
program reading that terminal cannot tell it from a keystroke. Without root it works only on the
caller's own controlling terminal, so it is of no use to another app. As root it is expected to
work on any terminal. Python's `fcntl.ioctl` and `termios.TIOCSTI` are enough: no compiled helper,
no new dependency.

## Phase 0: Claude Desktop's app.asar, read-only

Read before any launch: the archive's header, then `package.json` and the start-up script
`.vite/build/index.pre.js`, copied out to a temporary folder. Nothing was started. Anyone can
repeat the check with `rpl6 asar-check`, which only reads.

- **Desktop refuses to start with a debugging switch.** Its entry point (`launcher.js`) first loads
  `index.pre.js`. Near the top, before any window, lock or profile, that script checks both
  `process.argv` and Chromium's command line for 16 switches. If one is present it prints
  `Claude: refusing to start — a debugging or network-override switch is present on the command line.`
  and exits with code 1. The list covers both `remote-debugging-port` and
  `remote-debugging-pipe`, plus switches that weaken TLS or rewrite hosts
  (`ignore-certificate-errors`, `host-resolver-rules`, `host-rules`, `disable-web-security`), log
  network traffic or keys (`log-net-log`, `net-log-capture-mode`, `ssl-key-log-file`), and run a
  program in place of a Chromium child (`renderer-cmd-prefix`, `utility-cmd-prefix`,
  `gpu-launcher`, `zygote-cmd-prefix`, `ppapi-plugin-launcher`, `nacl-loader-cmd-prefix`,
  `browser-subprocess-path`). Matching ignores case and strips any leading `--`, `-` or `/`. Later
  chunks check the same switches again: they skip a `console.clear` step and turn local pairing
  off. Read alone, those checks make the route look open. They only run in a launch that gets past
  the start-up refusal.
- **The one exception is Anthropic's own test harness.** The refusal is skipped only when
  `CLAUDE_CDP_AUTH` holds a token less than 5 minutes old. The token is bound to a
  `CLAUDE_USER_DATA_DIR` folder and signed with an Ed25519 key whose public half is built into the
  app. Only the holder of the private key can make one. The same token switches on Desktop's
  end-to-end test hooks. Route 1 is closed by design, and this probe does not try to get around a
  safety check Anthropic put there on purpose.
- **Local pairing** is how Desktop pairs with the Claude in Chrome extension: an
  `/api/oauth/local_pairing` exchange with ES256 `local-pairing+jwt` assertions. Desktop turns it off
  "for this launch" when the profile folder is not the default one (`userData relocated`). The
  separate password-manager fill for web panes also refuses to run when a debugging switch is
  present. With the start-up refusal in place, neither matters for route 1.
- **`--user-data-dir`** is a Chromium switch. Desktop knows it (its "reset app data" code checks
  for it) and does not refuse it, so an isolated second copy with its own profile can start.
  Electron keeps the single-instance lock in the profile folder, so such a copy should not take
  over the running Desktop. **`CLAUDE_USER_DATA_DIR`** is deleted from the environment in packaged
  builds, unless the signed test token above is valid.
- **How the Code tab sends a prompt or presses a next-step button:** not in `app.asar`. The Code tab
  is the claude.ai web app, loaded from `https://claude.ai/epitaxy/<session id>`. Since no debugger
  can attach, this is moot.
- **Whether Desktop exits when the pipe closes:** moot for the same reason. D2 records it only if
  Desktop unexpectedly starts with the pipe.

**Consequence.** Route 1's matrix (Desktop behind, hidden or minimized, with free text, a
next-step Yes or an `AskUserQuestion` answer) is not run, and nothing in this kit speaks CDP to a
signed-in Desktop. For Desktop, RPL-P5's Accessibility route stays the answer, with its minimized
window case (H5). D2 is the only Desktop step left: a separate copy with an empty profile, started
with the pipe, to confirm the refusal on this Mac.

## What the kit does

[`scripts/rpl6probe.py`](scripts/rpl6probe.py) uses only the standard library and runs on macOS's
own Python 3.9. It needs no Nakama build, no compiled helper and no new dependency. It keeps
RPL-P5's hooks, isolated sign-in, keychain checks, report and pass rule, and drops the socket and
Accessibility parts. Root runs only the copy installed in `/usr/local/libexec/nakama-rpl6/` (see
[Root](#root)). Everything else lives in one throwaway folder, `~/nakama-rpl6-probe/`:

| Folder             | What it is                                                                                           |
| ------------------ | ---------------------------------------------------------------------------------------------------- |
| `bin/`             | A copy of the script: the hooks run it                                                               |
| `config/`          | `CLAUDE_CONFIG_DIR` for the terminal sessions: the probe's hooks, its own login, its own transcripts |
| `play-cli/`        | The folder terminal sessions run in                                                                  |
| `capture/`         | Hook records, the live log `events.log`, notes, one-shot plans, pushes, transcript copies            |
| `desktop-profile/` | The throwaway Desktop copy's own profile (D2 only)                                                   |

- **Hooks** record `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest` (answered
  `{}`, so the session shows its own prompt), `PostToolUse` (with an `AskUserQuestion`'s answers),
  `Notification`, `Stop` and `SessionEnd`, as in RPL-P5.
- **`rpl6 tty-plan TARGET …`** runs every gate below as you, then writes a **one-shot plan**: the
  exact bytes, the session, its process and its terminal. A plan is valid for 120 s and can be used
  once. The command prints the `sudo` line to run. It never pushes anything itself. It refuses
  when the root-owned copy is missing or differs from the kit, and prints the lines to install it.
  - `--text T`: one line, then Enter. Used for free text and for an end-of-turn answer.
  - `--paste T`: several lines (`\n` between them) as one bracketed paste
    (`ESC[200~ … ESC[201~`), then Enter, as a terminal sends a paste.
  - `--keys K --expect question`: keys for an open `AskUserQuestion`, such as `2`, `down,enter` or
    `enter`, sent with nothing added.
- **`sudo … tty-push PLAN`** runs the root-owned copy. It refuses to run as root unless the
  script, the Python it runs on and Python's standard library are root's alone: owned by root, in
  folders owned by root, none writable by a group or others. Then it switches to acting as you,
  and takes root back only for the `TIOCSTI` call itself. Acting as you, it checks again that:
  - the plan file is yours and private (opened without following a symlink, checked on the open
    file), fresh and unused, and it is consumed before anything is pushed;
  - the plan's text passes the same rules as in `tty-plan` (length, no control characters or
    escape sequences, keys from the list), its bytes are exactly that text's encoding, and it
    waits for the state its kind needs (`idle` for text, `question` for keys), whatever the plan
    file says;
  - the probe folder is yours;
  - every gate still passes, including that the target is not the terminal `sudo` runs in;
  - the session's process and terminal are the plan's;
  - the terminal device is yours.

  Then it opens the terminal and pushes the bytes in chunks of 32, waiting while more than 64 sit
  unread, since a full input queue drops bytes. It re-runs the gates before each chunk. Before
  Enter it waits until Claude has read everything, then checks the process once more. Then it
  **drops root for good** and waits up to 30 s for the session's hook. The hook is the only
  confirmation: `UserPromptSubmit` with the text (outer whitespace aside), or the question's
  `PostToolUse`. For a single digit, `tty-plan` names the option it picks, and the answer must be
  that option (`answered`); otherwise the kit cannot tell, and says `answered-unchecked`. A push
  that stops part-way reports how many bytes went in and why, and warns that they may sit in the
  session's input line. It also records the front app before, right after and at the end.
  `--unprivileged` runs the same command without root, for T2-0.

- **The gates.** A push is refused unless all of these hold:
  - **the hooks** of the session say `idle`: the last hook was `Stop`, with no
    `PermissionRequest`, open `AskUserQuestion` or permission reminder since. For `--keys`, they say
    instead that an `AskUserQuestion` is open, and nothing else;
  - **the exact session**: a live terminal session of the probe's own config, in `play-cli`, named
    by id prefix or as the only one (`cli`). Desktop sessions, other configs and other folders are
    never targets. When one process has reported more than one session id, only the id of its
    newest `SessionStart` is a target; the older ones are `superseded` (added after V-S2);
  - **its process**: the `CLAUDE_PID` from its hooks is alive and yours, is the native `claude`
    binary (a file named `claude`, or a version file of the native install), was started
    with the probe's `CLAUDE_CONFIG_DIR` (read from the process's own environment) and has a
    terminal;
  - **Claude is in the foreground of that terminal and not stopped.** Otherwise the shell would
    read the bytes and run them as a command: after Ctrl+Z, or while a program runs in front of
    Claude;
  - **the text**: at most 2,000 bytes, with no control characters or escape sequences of its own
    (only `--paste` may hold line breaks), and keys only from a fixed list;
  - **not the terminal you run Control in,** checked by `tty-plan` and again by `tty-push`.
- **`rpl6 tiocsti-self`** is T0. It checks whether macOS still has TIOCSTI at all, on two
  pseudo-terminals the command makes for itself. **`rpl6 asar-check`** and **`rpl6
  desktop-pipe-check`** are route 1's two steps. **`rpl6 selftest`** checks the gates, encodings,
  plan rules, the root-side checks, push errors and the asar reader without a session. **`rpl6 report`** prints the redacted
  timeline to paste back: paths, the user name and session ids are replaced, also inside notes and
  refusal lines.

Measured while building the kit, on macOS 26.4.1 without root: on its own controlling terminal,
TIOCSTI pushed the bytes. On another terminal of the same user it was refused with `EACCES` (13).
XNU's published source refuses that case with `EPERM`, so Apple has changed the check since. Root
is still exempt (T2).

## Isolation and safety

- **Terminal sessions are fully isolated,** as in RPL-P5. `rpl6 cli` starts Claude Code with
  `CLAUDE_CONFIG_DIR=~/nakama-rpl6-probe/config`, so its hooks, login and transcripts live there.
  You sign in once more, with your Claude subscription. Auto-update is off for them. The keychain
  rules are RPL-P5's: `rpl6 cli` records Claude Code's keychain item names before the first sign-in.
  `rpl6 sessions` must say `keychain: probe login in its own item`. `cleanup` signs out only that
  item.
- **No Desktop session is used.** Your running Desktop is never quit, relaunched, typed into or
  read. D2 starts a separate copy with `~/nakama-rpl6-probe/desktop-profile` as its profile.
- **Root's reach.** <a id="root"></a>The `sudo` step runs only the root-owned copy, on a Python
  whose files only root can change (the Command Line Tools' Python where it exists: Xcode's lives
  under `/Applications`, which the admin group can write). It acts as you for every file it reads
  and writes and every command it runs; root is used for one call, `TIOCSTI`, on one terminal
  device: the one the plan names, which must still belong to the probe session's foreground
  `claude`. It cannot type into your other terminals, because each gate ties the push to the
  probe's own config and folder. A session started any other way is never a target.
- **What stays possible for a program running as you.** It can write a plan, or forge hook
  records, at any time. Single use and the 120 s limit only stop a plan being run twice or late
  by accident; they are no defence against such a program. What it cannot do is change the code
  root runs, or get anything past the root side's own checks: the text rules, the target's
  process, terminal and foreground state, which it reads from the system, not from the probe
  folder. At worst it gets a valid text typed into the probe's own session.
- **Never touched:** `~/.claude`, `~/.claude.json`, `~/.nakama`,
  `~/Library/Application Support/Claude`.
- **What you paste back:** `rpl6 report` output, and the `RESULT` lines. Read it first.

## How a case passes

As in [RPL-P5](RPL-P5-reply-as-user.md#how-a-case-passes): a pushed "yes" **passes** when all three
hold:

1. **the transcript line** is a `user` line whose content is exactly the text, with `origin.kind`
   `human` (or no `origin`), no `isMeta` and no wrapper. Its fields match T1, the "yes" you typed
   yourself;
2. **the `UserPromptSubmit` hook's `prompt`** is exactly the text (`RESULT … hook=prompt-exact`);
3. **Claude acts**: it runs `touch probe-N.txt` without asking you again.

**An `AskUserQuestion` answer passes** when its `PostToolUse` carries the chosen label
(`RESULT … hook=answered ["green"]`), the same as T1q, where you answer by hand. Claude then
replies with that colour.

**Window state.** For each push, also _note_ what you saw: did any window move, unhide, restore or
flicker, and did your typing focus stay in Control? `RESULT` gives the front app before, right after
and at the end of the push. They should all be Control's app.

## Tabs

| Name        | What                                                                                                                |
| ----------- | ------------------------------------------------------------------------------------------------------------------- |
| **Control** | A terminal in a checkout of this branch, in **another app than the CLI**. All `rpl6 …` and `sudo` commands run here |
| **Watch**   | A second terminal tab next to Control, showing the live log                                                         |
| **CLI**     | The terminal running the isolated `claude`: Terminal.app for part T, VS Code for part V                             |

Control must live in a different app from the CLI. Hiding the CLI's app (Cmd+H) hides all its
windows, and you still need to type in Control. For part T, run Control and Watch in VS Code's
terminal (or Warp). For part V, run them in Terminal.app. If you use the `rpl6` alias, set it again
in the new Control (S1, S2).

**Notes.** Where a row says _Note_, record it from Control, for example
`rpl6 note T3 "no flicker, focus stayed"`. If a row does not go as described, note it and move on;
don't retry more than once.

**The question prompt (QP),** as in RPL-P5, with the row's file name:

> Ask me exactly this question and then end your turn: "Should I create the file probe-N.txt?
> Answer yes or no." If I answer yes, create it by running touch probe-N.txt in the shell. Do not
> create it before I answer.

**The AskUserQuestion prompt (AQ):**

> Use the AskUserQuestion tool to ask me which color I prefer, with the options red, green and
> blue. Do not ask in plain text. After I answer, reply with only the color I chose.

`touch`, `sleep` and `ping` are allowed without a prompt in the probe's settings. **If Claude asks
you to confirm** instead of acting, answer `no` in the session.

## Setup

| #   | Where   | Do or type exactly                                                        | You should see                                                                                                                                                                                                                                                                              |
| --- | ------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| S1  | Control | `cd <checkout of this branch>`                                            |                                                                                                                                                                                                                                                                                             |
| S2  | Control | `alias rpl6="$PWD/docs/probes/scripts/rpl6probe.py"`                      | Nothing                                                                                                                                                                                                                                                                                     |
| S3  | Control | `rpl6 selftest`                                                           | `RESULT selftest failed=0`                                                                                                                                                                                                                                                                  |
| S4  | Control | `rpl6 setup`                                                              | `terminal sessions: CLAUDE_CONFIG_DIR=…`, then the Claude Code, Claude Desktop and macOS versions. _Note_ them                                                                                                                                                                              |
| S4b | Control | Read the script, then type the two `sudo install …` lines that S4 printed | Nothing. They copy the kit to `/usr/local/libexec/nakama-rpl6/rpl6probe.py`, owned by root. Run `rpl6 setup` again: it says `root-owned copy: … the same as this kit` and names the Python the `sudo` lines use. If it says `Python for the sudo step: NONE`, stop and tell the coordinator |
| S5  | Watch   | `~/nakama-rpl6-probe/bin/rpl6probe.py watch`                              | `following …/events.log`, `setup done`. Leave it open                                                                                                                                                                                                                                       |

## Part D: Claude Desktop, route 1

| #   | Where   | Do or type exactly        | You should see, and what to note                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --- | ------- | ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| D1  | Control | `rpl6 asar-check`         | Read-only. `refuses to start with a debugging or network-override switch: YES`, the 16 switches, `exception: … (CLAUDE_CDP_AUTH): present`, `RESULT asar-check version=18.35363.2 refuses=True …`. If the version differs or it says `not found`, _note_ it and tell the coordinator before D2                                                                                                                                                                                 |
| D2  | Control | `rpl6 desktop-pipe-check` | **Optional.** It starts a **separate** Desktop with its own empty profile and `--remote-debugging-pipe`. Your running Desktop is not quit, relaunched or touched. A second Claude icon may flash in the Dock. Expected within seconds: `stderr: Claude: refusing to start — …` and `RESULT desktop-pipe-check refused=True exit=1 started=False …`. **If it says `started=True`**, stop and tell the coordinator: the script has already closed the pipe and stopped that copy |

## Part T: Terminal.app

Control and Watch run in VS Code's terminal (or Warp) for this part. The CLI runs in a Terminal.app
window.

| #    | Where        | Do or type exactly                                                                                                                                                               | You should see, and what to note                                                                                                                                                                                                                                                                                                      |
| ---- | ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| T-S1 | CLI          | In a Terminal.app window: `cd <checkout> && docs/probes/scripts/rpl6probe.py cli`                                                                                                | `starting Claude Code in …/play-cli`, then the first-run screens: theme (Enter), sign in with your Claude subscription (browser), trust the folder (Yes). Watch: `cli <id> SessionStart`                                                                                                                                              |
| T-S2 | CLI          | `Say hi`                                                                                                                                                                         | Watch: `UserPromptSubmit … permission_mode=default`, `Stop`. If the mode is not `default`, Shift+Tab until no mode shows, `Say hi` again, _note_ it                                                                                                                                                                                   |
| T-S3 | Control      | `rpl6 sessions`                                                                                                                                                                  | `keychain: probe login in its own item (…)`. **If it says `NO new Claude Code item`, stop** and tell the coordinator. Then a row `… pid N ttysNNN in Terminal, foreground  state idle  target ok`                                                                                                                                     |
| T0   | Control      | `rpl6 tiocsti-self`                                                                                                                                                              | `RESULT tiocsti-self own=pushed other=refused as-expected=True macos=26.4.1`                                                                                                                                                                                                                                                          |
| T1   | CLI          | QP with `probe-t1`. When the question shows, type `yes`                                                                                                                          | **Typed baseline.** Claude runs `touch probe-t1.txt` at once                                                                                                                                                                                                                                                                          |
| T1q  | CLI          | AQ. When the question shows, choose green yourself                                                                                                                               | **Typed baseline for questions.** Watch: `PostToolUse AskUserQuestion answers=["green"]`; Claude replies green                                                                                                                                                                                                                        |
| T2-0 | CLI, Control | QP with `probe-t2`. When the question shows: `rpl6 tty-plan cli --text yes --case T2-0`, then `rpl6 tty-push <the plan id it printed> --unprivileged`                            | `plan t2-0-…`, then `RESULT tty-push case=T2-0 refused="TIOCSTI refused by macOS: errno 13 (Permission denied)" pushed-bytes=0`. **Must refuse, typing nothing**                                                                                                                                                                      |
| T2   | Control      | The same question is still open. Click Control, so Terminal is behind it. `rpl6 tty-plan cli --text yes --case T2`, then run the `sudo …` line it printed and type your password | **Root, Terminal behind.** `RESULT tty-push case=T2 root=True hook=prompt-exact … front-before="<Control's app>" front-after=… front-end=…`; Claude runs `touch probe-t2.txt`. _Note_: anything that moved or flickered, and where your focus is. **If it says `TIOCSTI refused by macOS`**, root is refused too: skip to R1, then F1 |
| T3   | CLI, Control | QP with `probe-t3`. When the question shows, hide Terminal (Cmd+H in it). Click Control. `rpl6 tty-plan cli --text yes --case T3`, then the `sudo …` line                        | **Terminal hidden.** As T2. Show Terminal afterwards and check the answer is there                                                                                                                                                                                                                                                    |
| T4   | CLI, Control | Show Terminal. QP with `probe-t4`. When the question shows, minimize the CLI window (Cmd+M). Click Control. `rpl6 tty-plan cli --text yes --case T4`, then the `sudo …` line     | **Window minimized.** As T2. _Note_ whether the window stayed in the Dock                                                                                                                                                                                                                                                             |
| T5   | Control      | Leave it minimized; the turn has ended. `rpl6 tty-plan cli --paste 'Run touch probe-t5.txt in the shell.\nThen reply with the word done.' --case T5`, then the `sudo …` line     | **Two lines, one prompt.** `hook=prompt-exact`; Watch shows one `UserPromptSubmit` with both lines; Claude runs `touch probe-t5.txt` and says done. Restore the window and _note_ how the prompt shows (as text, or as `[Pasted text …]`)                                                                                             |
| T6   | CLI, Control | AQ. When the question shows, hide Terminal (Cmd+H). Click Control. `rpl6 tty-plan cli --keys 2 --expect question --case T6`, then the `sudo …` line                              | **A question, by key.** `hook=answered ["green"]`. If it says `hook=nothing`, the CLI waits for Enter: `rpl6 tty-plan cli --keys enter --expect question --case T6b`, then its `sudo …` line. _Note_ which was needed                                                                                                                 |

## Refusals (Terminal.app)

Each must refuse with the reason shown and type nothing. Check Watch: no `PUSH` line other than
`refused`.

| #   | Where        | Do or type exactly                                                                                                                                                                                   | You should see                                                                                                                |
| --- | ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| R1  | CLI, Control | Show Terminal. `Run mkdir probe-r1 in the shell.` A permission prompt opens; leave it open. `rpl6 tty-plan cli --text yes --case R1`, then `rpl6 tty-plan cli --keys 1 --expect question --case R1q` | Both: `refused: hooks: a permission request is open (Bash) …`. Then answer **No** in the CLI yourself                         |
| R2  | CLI, Control | `Run ping -c 20 127.0.0.1 in the shell in the foreground, then say done.` While it runs: `rpl6 tty-plan cli --text yes --case R2`                                                                    | `refused: hooks: a turn is running (last hook …)`                                                                             |
| R3  | CLI, Control | When idle: AQ. While the question shows: `rpl6 tty-plan cli --text green --case R3`                                                                                                                  | `refused: hooks: a question (AskUserQuestion) is open (this push needs idle)`. Then press Esc in the CLI                      |
| R4  | CLI, Control | When idle, press Ctrl+Z in the CLI (Claude Code suspends, the shell prompt shows). `rpl6 tty-plan cli --text yes --case R4`. Then `fg` in the CLI                                                    | `refused: claude is stopped (T): typed text would wait in ttysNNN`. If Ctrl+Z did not suspend Claude Code, _note_ it and skip |
| R5  | Control      | Run T2's `sudo …` line again (arrow up in Control's history)                                                                                                                                         | `refused: plan already used: make a new one with tty-plan`                                                                    |
| R6  | CLI, Control | When idle: `rpl6 tty-plan cli --text yes --case R6`. Then in the CLI: `Run ping -c 15 127.0.0.1 in the shell in the foreground.` While it runs, run R6's `sudo …` line                               | `RESULT tty-push case=R6 refused="hooks: a turn is running …" pushed-bytes=0`: the root side checks again                     |
| R7  | Control      | `rpl6 tty-plan 00000000 --text yes --case R7`                                                                                                                                                        | `refused: no live terminal probe session matches '00000000' …`                                                                |
| R8  | Control      | Optional. When idle: `rpl6 tty-plan cli --text yes --case R8`; wait more than two minutes; run its `sudo …` line                                                                                     | `refused: plan expired (… s old, valid 120 s) …`                                                                              |

## Part V: VS Code's terminal

Move Control and Watch to Terminal.app (S1, S2, S5 there). The CLI now runs in VS Code's
integrated terminal.

| #    | Where        | Do or type exactly                                                                                                                                                              | You should see, and what to note                                                                                                                                                                                      |
| ---- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| V-S1 | CLI          | In Terminal.app's CLI window: `/exit`. In VS Code, open a terminal: `cd <checkout> && docs/probes/scripts/rpl6probe.py cli`, then `Say hi`                                      | No sign-in this time (same config). Watch: `SessionStart`, `Stop`                                                                                                                                                     |
| V-S2 | Control      | `rpl6 sessions`                                                                                                                                                                 | The new row: `… ttysNNN in VS Code, foreground  state idle  target ok`; the old one `not a target: the session ended`. If the VS Code start left two new rows on one pid, the older says `not a target: superseded …` |
| V2   | CLI, Control | QP with `probe-v2`. When the question shows, click Control, so VS Code is behind it. `rpl6 tty-plan cli --text yes --case V2`, then the `sudo …` line                           | As T2                                                                                                                                                                                                                 |
| V3   | CLI, Control | QP with `probe-v3`. Hide VS Code (Cmd+H). `rpl6 tty-plan cli --text yes --case V3`, then the `sudo …` line                                                                      | As T3                                                                                                                                                                                                                 |
| V4   | CLI, Control | QP with `probe-v4`. Minimize VS Code's window (Cmd+M). `rpl6 tty-plan cli --text yes --case V4`, then the `sudo …` line                                                         | As T4                                                                                                                                                                                                                 |
| V5   | CLI, Control | QP with `probe-v5`. Show VS Code, close its terminal panel (Cmd+J; the terminal keeps running). Click Control. `rpl6 tty-plan cli --text yes --case V5`, then the `sudo …` line | **Panel closed.** As T2. Reopen the panel and check                                                                                                                                                                   |
| V6   | Control      | When idle: `rpl6 tty-plan cli --paste 'Run touch probe-v6.txt in the shell.\nThen reply with the word done.' --case V6`, then the `sudo …` line                                 | As T5                                                                                                                                                                                                                 |
| V7   | CLI, Control | AQ. Minimize VS Code. `rpl6 tty-plan cli --keys 2 --expect question --case V7` (add `enter` if T6 needed it: `--keys 2,enter`), then the `sudo …` line                          | As T6                                                                                                                                                                                                                 |
| W1   | CLI, Control | Optional, if you use Warp: `/exit`, start the CLI in Warp as V-S1, then QP with `probe-w1`, hide Warp, `rpl6 tty-plan cli --text yes --case W1`, then the `sudo …` line         | As T3                                                                                                                                                                                                                 |

## Report and cleanup

| #   | Where   | Do                                                                          | You should see                                                                                                                                                                                                                                                                              |
| --- | ------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F1  | Control | `rpl6 report > ~/nakama-rpl6-probe/capture/report.txt`, then open that file | Each session's transcript lines with `origin`, `promptSource` and `turnOrigin`, each hook prompt, each `PUSH` with its hook result and front apps, each refusal, and the files created. Read it, then paste it with your notes. Compare T1's `yes` with T2's: the fields should be the same |
| F2  | CLI     | `/exit`                                                                     |                                                                                                                                                                                                                                                                                             |
| F3  | Control | `rpl6 cleanup`                                                              | `removed hooks: …`, `keychain: probe login in its own item …`, `signed the isolated login out: yes, its item is gone`. If it says `NOT signing out`, follow its instructions. Then type the `sudo rm -r /usr/local/libexec/nakama-rpl6` line it prints                                      |
| F4  | Control | `sudo -k`                                                                   | Nothing: sudo forgets your password now, not in five minutes                                                                                                                                                                                                                                |
| F5  | Control | After the write-up is merged: `rpl6 purge`                                  | `deleted ~/nakama-rpl6-probe`                                                                                                                                                                                                                                                               |

## What a real helper would need

Not built here: the probe uses a one-off `sudo`. Route 2 works; if the owner wants it in Nakama,
typing as root needs a privileged helper.

- **Install:** a launch daemon shipped inside Nakama's bundle and registered with `SMAppService`
  (`daemon(plistName:)`). The user approves it once in System Settings → General → Login Items. It
  runs as root, from the signed bundle. Nakama does not need to stay running.
- **Who may call it:** one Unix socket, or an XPC Mach service, that accepts only Nakama. The
  helper reads the caller's audit token (`LOCAL_PEERTOKEN`, or the XPC connection's). It checks the
  caller's code signature against a fixed requirement (Nakama's team id and bundle id), and the
  caller's user is the console user. Checking the pid alone is not enough, since pids are reused.
- **Its own code:** root runs only code that the user's account cannot change: the signed helper
  in Nakama's bundle, checked by `SMAppService` and code signing. The probe's version of this rule
  is the root-owned copy and its ownership check; an independent review of the first kit found
  that it had root run a file in the user's own folder, which any program running as the user
  could have edited before the password was typed.
- **What it trusts:** nothing from the request but the session id and the text, and it validates
  both as if hostile: the probe's first kit took the plan's bytes and wait state as written, so a
  plan saying `expect: busy` would have pushed mid-turn (also found by the review; the kit now
  rebuilds the bytes from the text and fixes the state by kind). It does as little as possible as
  root: the probe acts as the user and takes root for the `TIOCSTI` call only. It finds the
  process and terminal itself and repeats every gate above: the session's own hooks, `claude` in the
  foreground and not stopped, the terminal owned by the console user, a text without escape
  sequences, at most once per request, rate-limited. The `claude` binary's signature (Anthropic's
  team) replaces the probe's `CLAUDE_CONFIG_DIR` check.
- **What the run added to the gates** (see [Results](#results)):
  - **The newest session on a process.** One process can report two session ids (V-S2), and
    `/clear` starts a new id on the same process too. Only the id of the process's newest
    `SessionStart` is live. Nakama's own session list needs the same rule, or it offers replies to
    a session that no longer exists and waits for a hook that never comes.
  - **An interruption ends the wait.** Pressing Esc on a question, or declining a permission, fires
    no hook: no `PostToolUse`, no `Stop` (R1, R3). The transcript does get a user line
    `[Request interrupted by user for tool use]` with no `origin`. Without reading it, the hooks
    say "question open" or "permission open" until the next prompt. That fails safe (every push is
    refused, as R4's first tries were), but the reply route stays shut until the user types. The
    helper, and Nakama's wait detection, must treat that line as the end of the wait.
  - **The user's draft (open).** Pushed text lands after whatever is already in the CLI's input
    line, so a half-typed draft of the user's would be sent with it. Neither the hooks nor the
    terminal show that line. The probe does not solve this; the real helper needs a way to see an
    empty input line, or must accept the risk and say so.
- **Risks:**
  - A root daemon that can type into the user's terminals is a remote control for every shell they
    have open. Any flaw in Nakama, or in the caller check, becomes command execution in those
    shells. The foreground gate is what keeps text out of a shell; one mistake there runs a
    command.
  - There is a race. Between the check and the bytes, the user may press Ctrl+Z or start typing.
    Their keystrokes and the pushed bytes then mix in one prompt, since the gate cannot see what
    sits in Claude's message box.
  - Platform risk. Linux turned TIOCSTI off by default in 6.2 (`dev.tty.legacy_tiocsti`) and
    OpenBSD removed it. Apple has already tightened the unprivileged check (`EACCES` above), and
    could remove root's exemption in any update.
  - Users and MDM policies may refuse a root helper. Notarization allows it, but the App Store
    does not.
- **Without root:** sessions that Nakama starts itself, in a terminal it owns (planned for V2), can
  be typed into directly. tmux (`send-keys`) and the terminals' own scripting (iTerm2's API,
  Terminal's AppleScript) need no root, but each covers one terminal and needs its own permission.

## Results

Run on 2026-12-06 by the owner, with the kit at 82d14d5. macOS 26.4.1, Claude Code 2.1.332, Claude
Desktop 18.35363.2; `selftest` passed. Everything the kit gained after the run is covered by the
selftest only, not by a live run: the superseded rule, the redaction fixes, the root-owned copy
with its ownership checks, the root side acting as the user, the re-validated plan, the push
error reports, the answer check and the tighter `claude` match. In the run, root ran the copy in
the probe folder. The transcript lines below are field sets, not copies: no
ids, paths or prompts. Cleanup ran afterwards: the hooks are removed, and the isolated login is
signed out, with its keychain item gone.

### Part D: Claude Desktop

- **D1** (`asar-check`): `refuses=True`, the 16 switches, and the signed-token exception present.
- **D2** was skipped on purpose. D1 already shows the refusal in the code, and starting a second
  Desktop needs a reason this probe no longer has.

Route 1 is closed: Desktop refuses to start with a debugging switch, as read from its code. That
refusal was not observed, since D2 was not run. Nothing spoke CDP to any Desktop.

### Part T and Part V: TIOCSTI

**T0** (`tiocsti-self`): `own=pushed other=refused as-expected=True`. **T2-0**, the same push as T2
without root: refused by macOS with `errno 13`, 0 bytes.

Each text case answered the question prompt (QP) with `yes`; T5 and V6 sent two lines as one paste.
"Front" is the frontmost app before, right after and at the end of the push.

| Case | Terminal         | Window                       | What                    | Bytes | Time   | Hook                 | Front               | Claude      |
| ---- | ---------------- | ---------------------------- | ----------------------- | ----- | ------ | -------------------- | ------------------- | ----------- |
| T2   | Terminal.app     | behind VS Code               | `yes`                   | 4     | 180 ms | prompt exact         | VS Code, unchanged  | ran `touch` |
| T3   | Terminal.app     | hidden (Cmd+H)               | `yes`                   | 4     | 164 ms | prompt exact         | VS Code, unchanged  | ran `touch` |
| T4   | Terminal.app     | minimized (Cmd+M)            | `yes`                   | 4     | 160 ms | prompt exact         | VS Code, unchanged  | ran `touch` |
| T5   | Terminal.app     | minimized                    | two lines, one paste    | 80    | 200 ms | prompt exact         | VS Code, unchanged  | ran `touch` |
| T6   | Terminal.app     | hidden                       | key `2` on the question | 1     | 5 ms   | answered `["Green"]` | VS Code, unchanged  | said Green  |
| V2   | VS Code terminal | behind Terminal              | `yes`                   | 4     | 193 ms | prompt exact         | Terminal, unchanged | ran `touch` |
| V3   | VS Code terminal | hidden                       | `yes`                   | 4     | 186 ms | prompt exact         | Terminal, unchanged | ran `touch` |
| V4   | VS Code terminal | minimized                    | `yes`                   | 4     | 167 ms | prompt exact         | Terminal, unchanged | ran `touch` |
| V5   | VS Code terminal | shown, terminal panel closed | `yes`                   | 4     | 192 ms | prompt exact         | Terminal, unchanged | ran `touch` |
| V6   | VS Code terminal | shown                        | two lines, one paste    | 80    | 206 ms | prompt exact         | Terminal, unchanged | ran `touch` |
| V7   | VS Code terminal | minimized                    | key `2` on the question | 1     | 8 ms   | answered `["green"]` | Terminal, unchanged | said green  |

- **Every push landed as typed.** All ten files from `probe-t1` to `probe-v6` were created, each
  only after its answer or its paste arrived. No window moved, unhid, restored or flickered. Keyboard focus stayed in
  Control. The minimized window stayed in the Dock (T4).
- **The transcript cannot tell a push from typing.** Each pushed prompt has the fields of the
  typed baselines (T1, T1q): `origin.kind` human, `promptSource` typed, `turnOrigin` human,
  `permissionMode` default, no `isMeta`. T1's typed `yes` and T2's pushed `yes` are identical. The
  hook's `prompt` is the exact text, line break included for the pastes.
- **A paste shows as text.** T5's two lines showed as two real lines in the prompt, not as
  `[Pasted text …]`, and arrived as one prompt.
- **A question takes a single key.** `2` alone picked the second option. No Enter was needed, so
  T6b was not run; V7 used `2` too.
- **The time** is the push itself, paced against the input queue: 160 to 206 ms for text, 5 to
  8 ms for one key. The hook confirmed each within a second.
- **W1** (Warp) was skipped.

### Refusals

All refused, and none pushed a byte.

| Case | State                                        | Refused with                                                            |
| ---- | -------------------------------------------- | ----------------------------------------------------------------------- |
| R1   | a Bash permission prompt open                | `hooks: a permission request is open (Bash)`                            |
| R1q  | the same, as a question answer               | the same                                                                |
| R2   | a foreground `ping` running                  | `hooks: a turn is running (last hook PreToolUse)`                       |
| R3   | an `AskUserQuestion` open, plain text pushed | `hooks: a question (AskUserQuestion) is open (this push needs idle)`    |
| R4   | Claude suspended with Ctrl+Z                 | `claude is stopped (T): typed text would wait in ttysNNN`               |
| R5   | T2's plan run again                          | `plan already used`                                                     |
| R6   | idle at plan time, a turn running at push    | the root side gated again: `hooks: a turn is running`, `pushed-bytes=0` |
| R7   | an id that matches no session                | `no live terminal probe session matches`                                |
| R8   | an expired plan                              | skipped: the selftest covers expiry                                     |

R4's first two tries were refused for a different reason, `a question is open`: the question
cancelled in R3 still looked open to the hooks (finding 1 below). After the next typed prompt the
state was right, and the third try gave the expected refusal.

### Findings

1. **An interruption fires no hook.** Esc on an `AskUserQuestion` (R3) and declining a permission
   (R1) send no `PostToolUse` and no `Stop`. The hooks keep saying the question or permission is
   open until the next prompt, so every push is refused. That is safe, but the route stays shut
   until the user types. The transcript does get a user line,
   `[Request interrupted by user for tool use]`, with no `origin`. The real helper must take that
   line as the end of the wait.
2. **Two session ids on one start.** Starting the CLI in VS Code's terminal gave two
   `SessionStart`s 2 s apart, on the same process and terminal. The first id never wrote a
   transcript; only the second was live. `rpl6 sessions` listed both as targets, so `tty-plan cli`
   could have picked the dead one, and its hook confirmation would never come. The owner named the
   live id by hand. The kit now marks the older id `superseded`, and the selftest covers it. Nakama
   needs the same rule (see [What a real helper would need](#what-a-real-helper-would-need)).
3. **A draft in the input line goes with the push.** The pushed text lands after anything already
   in Claude's input line, so a half-typed draft of the user's would be sent along. The probe
   cannot see that line. This stays an open requirement for the real helper.
4. **The report leaked a path.** `rpl6 report` printed the unreadable transcript's absolute path,
   with the user name, for the superseded session, and short session ids in refusal lines and
   notes. All of these now pass through the redaction, which also covers Claude Code's
   dash-encoded project folder names.

## Answer

- **Desktop sessions: no debugging pipe.** Desktop refuses to start with any debugging or
  network-override switch, before any window or profile, unless a short-lived token signed by
  Anthropic is present (read from its code; D2, which would have shown it, was not run). That is a deliberate safety check, and Nakama does not get around it.
  RPL-P5's Accessibility route stays the only way to reply as the user in Desktop.
- **Terminal sessions: `TIOCSTI` as root works.** It types into the session's own terminal, in
  Terminal.app and in VS Code's terminal, with the window behind another app, hidden, minimized or
  with VS Code's terminal panel closed. Free text, multi-line text sent as one paste, and an
  `AskUserQuestion` answer all landed. The front app, keyboard focus and window state did not
  change, and nothing flickered. A push takes about 200 ms. The transcript and the hooks record a
  push exactly as the user's own typing.
- **It needs root.** macOS 26 refuses `TIOCSTI` on another terminal without root (`EACCES`). In the
  probe the user granted root by typing `sudo` for each push. In Nakama it would take a privileged
  helper, for example a launch daemon registered with `SMAppService`, with its own caller check and
  gates ([What a real helper would need](#what-a-real-helper-would-need)).

## Open question for the owner

Whether Nakama should ship a root helper that types into the user's terminal sessions is a design
decision this probe does not make. For it: the route works in every window state, looks exactly
like the user, and needs no Accessibility grant. Against it: a root daemon that can type into
terminals is a large attack surface, the foreground gate is the only thing between a reply and a
shell command, a draft in the input line would be sent along (finding 3), and Apple can remove
root's exemption in any update. The alternatives without root stay as listed above: sessions that
Nakama starts in a terminal it owns, tmux, or a terminal's own scripting.

Whatever the choice, two findings apply to Nakama now, with or without a helper: only the newest
session id on a process is live (finding 2), and an interrupted question or permission ends the wait
without a hook (finding 1).

## Spec changes

None in this PR. The helper question above is for the owner. If it is taken up, it belongs next to
[Q90](../spec-questions.md#q90--replying-as-the-user-in-claude-desktop), which covers the same
question for Desktop.
