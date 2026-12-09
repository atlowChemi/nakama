# RPL-P7: images as the user, and a minimized Desktop restored out of sight

> [!CAUTION]
>
> - **Never quit or relaunch Claude Desktop for this probe.** Desktop runs as a single instance:
>   quitting it ends every running Code-tab session, including the session that walks you through
>   these steps. No step quits or relaunches Desktop, or touches its app bundle or its settings.
>   The kit does change the running app: it turns on `AXManualAccessibility` (Electron's
>   accessibility tree, as RPL-P5 did; `cleanup` turns it off), moves and restores its window, and
>   presses its Edit > Paste menu item, its Send button and its attach button in the probe session.
> - **The kit moves Desktop's window and uses your pasteboard (clipboard).** It writes the window's
>   frame and your pasteboard to private files before it changes either, and puts both back on
>   every way out it controls: success, a refusal, an error. Ctrl+C and SIGTERM do not cut it short
>   while it holds them: the helper ignores both until it has put things back, and `rpl7` waits for
>   it. A crash or `kill -9` leaves the saved files behind. If a row ends with
>   `WINDOW NOT BACK AS IT WAS`, run `rpl7 ax recover` before anything else. If a note says a saved
>   pasteboard is waiting, run `rpl7 pb-restore`.
> - **`send-image --activate` makes Desktop the active app for a moment,** from just before the
>   paste until the image and the text are in the composer, then hands activation back to the
>   app you were in (unless you have moved to another app meanwhile). In that time your own
>   keystrokes would go to Desktop: keep your hands off the keyboard until its `RESULT` line.
>   Clicking another app is fine. It prints how long it was (`active-ms`), and Ctrl+C stops it
>   and hands activation back.
> - **The terminal cases run a script as root,** as in RPL-P6. You type each `sudo` command
>   yourself, in Control, and you type your password only into sudo's own prompt. Root runs only a
>   copy you install into `/usr/local/libexec/nakama-rpl7/`. Read the script first, remove the copy
>   at cleanup (F4) and finish with `sudo -k`.

- **Date and versions:** kit built 2026-12-07, for macOS 26.4.1, Claude Code 2.1.332, Claude
  Desktop 18.35363.2. The live run is under way.
- **Issue:** none.
- **Answer, short:** not complete yet. See [Results](#results).
- **Question:** RPL-P5 and RPL-P6 left two gaps.
  1. **Part O: a minimized Desktop restored out of sight.** RPL-P5's H5v types into a minimized
     Desktop by restoring its window (`AXMinimized` false), typing, pressing Send and minimizing it
     again. It works, but the window shows for about five seconds. Can the window be restored where
     nobody sees it: moved off-screen while minimized and then restored, moved off-screen right
     after it is restored, or restored inside the hidden app? And is the frame always put back
     exactly?
  2. **Part I: an image as the user.** Can a script give a session an image (with optional text) so
     that it arrives exactly as if the user had pasted it? In Desktop, through the pasteboard and
     Desktop's own **Edit > Paste** menu item pressed through Accessibility (no activation, which
     fails from the background on macOS 26), or Cmd+V posted to Desktop's process only, or the
     composer's attach button and its file panel. In a terminal session (Terminal.app and VS Code),
     through the pasteboard and Ctrl+V pushed with `TIOCSTI` as root, which Claude Code turns into
     `[Image #N]`; or by typing or pasting the image's file path.

## Why

Nakama answers sessions on the user's behalf. RPL-P5 showed that Desktop accepts typed text through
Accessibility while it is behind another app or hidden, and while minimized only by restoring the
window, which the user sees. RPL-P6 showed that `TIOCSTI` as root types into a terminal session in
every window state. Neither tested images, and a reply sometimes needs one: a screenshot, a diagram,
a photo of a whiteboard. If neither route can carry an image, Nakama's reply box must say so instead
of dropping it.

## What the kit does

[`scripts/rpl7probe.py`](scripts/rpl7probe.py) uses only the standard library and runs on macOS's
own Python 3.9. [`scripts/rpl7-ax.swift`](scripts/rpl7-ax.swift) is its Accessibility helper. It is
compiled together with RPL-P5's [`rpl5-ax.swift`](scripts/rpl5-ax.swift) (without its last lines,
the command dispatch), so the screen gate, the composer checks, the hook idle check and the refusals
are exactly RPL-P5's. `setup` compiles both with the Xcode Command Line Tools. No new dependency.
The terminal side is RPL-P6's: one-shot plans, `TIOCSTI` as root from a root-owned copy, with root
used only for the `TIOCSTI` call. Everything else lives in one throwaway folder,
`~/nakama-rpl7-probe/`:

| Folder           | What it is                                                                                      |
| ---------------- | ----------------------------------------------------------------------------------------------- |
| `bin/`           | A copy of the script (the hooks run it) and the compiled helper `rpl7-ax`                       |
| `config/`        | `CLAUDE_CONFIG_DIR` for the terminal sessions: the probe's hooks, its own login and transcripts |
| `play-cli/`      | The folder terminal sessions run in; holds copies of the test images                            |
| `play-desktop/`  | The folder Desktop sessions run in; `.claude/settings.json` holds the probe's hooks             |
| `images/`        | The test images: 160 x 120 PNGs, one solid colour each, made by the script. Nothing downloaded  |
| `capture/`       | Hook records, the live log `events.log`, notes, plans, pushes, the helper's output              |
| `capture/state/` | While a case runs: the saved window frame and the saved pasteboard, mode 0600                   |

- **Hooks** record `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest` (answered
  `{}`), `PostToolUse`, `Notification`, `Stop` and `SessionEnd`, as in RPL-P5 and RPL-P6.
- **The test images** are named after their colour: `red`, `green`, `blue`, `orange`, `purple`,
  `yellow`, `pink`, `teal`, `brown`, `white`. Each case uses another colour and asks Claude to name
  it, so the answer shows that the image itself reached the model. `rpl7 images` lists them.
- **`rpl7 ax frame`** is read-only: Desktop's window frame, minimized, hidden, the visible area.
- **`rpl7 ax focus-info`** is read-only: where Desktop's keyboard focus is. It prints the app's
  focused element (role, subrole, DOM classes and id, never values or text) and how it stands to
  the probe composer (`box`, `inside-box`, `ancestor-of-box`, `elsewhere`, `none`). It also prints
  the focused window, the composer's own `AXFocused` and the verdict the send would reach.
- **`rpl7 ax restore-send TEXT --variant V`** (Part O). The window must be minimized. The helper
  runs RPL-P5's gate (the hooks say idle, the probe session is the one on screen, no dialog, no
  permission or question buttons, an empty composer), writes the window's frame, minimized and
  hidden state to `capture/state/window.json`, and restores the window in one of four ways:

  | Variant  | How the window is restored                                                  |
  | -------- | --------------------------------------------------------------------------- |
  | `plain`  | `AXMinimized` false, as RPL-P5's H5v: the baseline                          |
  | `before` | Move the minimized window off-screen (`AXPosition`), then restore it there  |
  | `after`  | Restore it, then move it off-screen at once                                 |
  | `hidden` | Hide Desktop (as Cmd+H does), then restore the window inside the hidden app |

  `--corner sliver` (default) puts the window's top-left corner one point inside the screens'
  bottom-right corner, since macOS may pull a window that is wholly off-screen back into view.
  `--corner far` puts it far past every screen. Then it gates again on the fresh tree, focuses the
  composer, types the text, presses Send, and puts the window back: the frame while it is still off
  in the corner (or minimized), then minimized and hidden as before. It checks the frame reads back
  within a point. If it does not, it restores the window the visible way (restore, set the frame,
  minimize) and says so. A sampler reads the window every 40 ms throughout: `visible-ms` is how long
  any of it was on a screen while shown, `max-visible-area` the most square points that were.
  `--dry` moves the window and puts it back without typing anything.

- **`rpl7 ax attachments [--baseline]`** lists what is new around the composer since a baseline
  taken with an empty composer, so the kit can tell when an image has been attached without
  guessing labels.
- **`rpl7 ax send-image NAME [TEXT] --via menu|postpid [--restore V]`** (Part I, Desktop). The
  gate, plus no attachment in the composer. Then it focuses the composer inside Desktop (no
  activation) and refuses unless the focus is the probe composer, by
  [the focus rule](#the-focus-rule): both routes paste into whatever has Desktop's focus. Only then
  does it save every item and type on the
  pasteboard to `capture/state/pasteboard.plist` and put the image on it (as PNG and TIFF). It checks
  the focus once more and pastes: `menu` presses Desktop's own **Edit > Paste** menu item through
  Accessibility (exact title, not "Paste and Match Style"); `postpid` posts Cmd+V to Desktop's
  process only. It waits up to 5 s for an attachment to show, puts the pasteboard back, types the
  text and presses Send. `--restore V` restores a minimized window first, as Part O.
  - `--activate plain|offscreen` makes Desktop the active app for the paste and the text (I1's
    live run showed that neither route pastes while Desktop is in the background). Everything up
    to the paste is as above. Then it notes the app in front, activates Desktop
    (`NSRunningApplication`, then ignoring other apps, then `AXFrontmost`), and waits up to 2 s
    until Desktop is active and its focused element is the probe composer (`app-focus`; it
    focuses the composer once more if needed), or refuses. It pastes and waits for the
    attachment. While Desktop is still active and its tree live, it sets the text (`AXValue`)
    and waits up to 1 s for it to read back in the composer (`typed-while-active=true
    text-in-box=… text-gate-ms=… text-check-ms=…`). Then it hands activation back. Only after that
    does it press Send, from the background. If the text does not read back, it hands activation
    back, puts the pasteboard back and refuses at `text` without pressing Send, so the image never
    goes out without its text.
    - **Give-back** goes to the app that was in front just before activating, and only if Desktop
      is still in front then. If you moved to another app while Desktop was active, you are left
      there: `give-back=skipped-user-moved(<that app>)`.
    - **`plain`** activates the window where it is, so it comes on top. **`offscreen`** first moves
      a shown window to Part O's sliver corner and puts the frame back right after give-back; with
      a minimized window it needs `--restore before` or `after`, which park it there. A minimized
      window without `--restore` is refused.
    - **Hidden.** A hidden Desktop is refused unless `--allow-unhide`. Then it parks the window
      while hidden (offscreen), unhides Desktop without activating it (`AXHidden` false, else
      `unhide`), and for 0.5 s moves the window back to the corner whenever it shows
      (`visible-area-unhidden=` the most it showed, `reparks=`, `visible-area-reparked=`). Only then
      does it activate. Give-back hides Desktop again (`rehide=`).
    - **It prints** `activate-how=`, `active-check=` (what read the active state: `ax-frontmost`,
      `ax-focused-app` or the `cached` value), `active-ms=` (from asking for activation until give-back
      is done), `give-back=`, `front-restored=true|false|skipped(the front app)`,
      `visible-area-active=` and the sampler's `visible-ms` and `max-visible-area`. `visible-ms`
      counts a shown window on a screen even under other windows: `active-ms` is the time it was
      on top.
    - **After the paste** every poll reads a fresh tree and finds the composer again, so a window
      just restored does not leave it reading old elements (`box-repinned-after-paste=`). An
      attachment counts when new elements show around the composer, or when a Send button became
      enabled with no text in the composer (`attach-sign=ax-new|send-enabled`). The reads run in
      the background, so activation is handed back on time even in the middle of one: 1.5 s
      after it was asked for, or 1 s after the paste if that is later. A text read back still
      missing then gets the rest of its 1 s after give-back (`text-in-box-after-give-back=`). If
      no attachment showed by then, the kit keeps looking until 5 s after the paste; one seen only
      then is refused at `attached-late` without Send, since its text can no longer go in while
      Desktop is active.
      It also prints `attach-reads=`, `attach-last-boxes=`, `attach-last-scope=`,
      `attach-last-sends-enabled=` and `visible-area-after-paste-max=`.
    - **An attachment already there.** Every gate that wants an empty composer (send-image,
      attach-panel, the text sends, `attachments --baseline`) also refuses when a Send button is
      enabled with no text: `the composer may already hold an attachment (Send is enabled with no
      text)`. Send stays disabled on an empty composer, so this is the reliable sign (I0, IR2).
      The baseline diff (new elements around the composer) is kept, but it missed an image
      already in place (IR2). The first gate prints `scope=`, `baseline=`, `gone-since-baseline=`
      and `sends-enabled=` to show why.
    - **Once a paste was tried**, a refusal or an unconfirmed send reports
      `left-in-box=unknown-paste-attempted` and a line asking you to look at Desktop's composer:
      remove any image or text there by hand. The kit never clears the composer.
- **`rpl7 ax attach-panel LABEL [TEXT] [--path NAME]`** presses the composer's attach button
  `LABEL` (as `locate` lists it), and reports the file panel it opens. With `--path`, it tries to
  pick the image there: Cmd+Shift+G posted to Desktop's process, the path set through Accessibility,
  Return, then Open. The panel is always cancelled unless it opened the file.
- **`rpl7 tty-plan TARGET --image NAME [--text T] --case L`** (Part I, terminal) runs RPL-P6's gates
  as you, saves your pasteboard and puts the image on it, then writes a one-shot plan: Ctrl+V
  (0x16), the text, Enter. `sudo … tty-push PLAN` re-checks every gate and the plan as RPL-P6 does,
  checks the pasteboard still holds that image and nothing was copied since (and refuses when it
  cannot check, rather than paste whatever is there), pushes Ctrl+V, waits 3 s
  for Claude Code to read the image, pushes the text and Enter, drops root, waits for the hook,
  looks for the image in the session's transcript, and puts your pasteboard back. Every refusal
  puts it back too, an expired or unreadable plan included; where the kit cannot (it refused before
  it knew your folder was yours), it says to run `rpl7 pb-restore`. Ctrl+C or SIGTERM during the
  push stops it, puts the pasteboard back, prints a `RESULT` line and says how many bytes went in
  and may sit in the session's input line.
  - `--paste-path NAME [--text T]` pushes the image's path as a bracketed paste, which is what a
    terminal sends when a file is dropped on it, then the text and Enter.
  - `--text "… {path} …" --with-path NAME` types the image's path as plain text.
- **`rpl7 pb-info`** prints the pasteboard's types and counts, never its contents. **`rpl7
  pb-image NAME`** saves your pasteboard and puts an image on it, for the by-hand baselines. **`rpl7
  pb-restore`** puts a saved pasteboard back; `--force` puts it back over a newer copy, `--discard`
  deletes it and leaves the pasteboard as it is.
- **Confirmation.** A send counts only by the probe session's own reports: its `UserPromptSubmit`
  hook with the text, and for an image case its own transcript.
  - **The hook.** Part O's text-only sends must match exactly. For image cases one thing is
    loosened: image tags such as `[Image #1]` are taken out of the prompt and runs of whitespace
    collapsed before comparing, since attaching an image may add a tag next to the text. The result
    still names the tag (`prompt-with-image-tag "…"`), so it can be compared with the by-hand
    baseline.
  - **The transcript.** A `user` line after the send with an image block that is the case's own
    test image: matched by its bytes (`test-image=exact red`) or, when Claude Code re-encoded it, by
    the colour of its centre pixel (`test-image=re-encoded, looks red`). Any other image, a
    different colour or `test-image=unknown`, is reported as `MISMATCH` and does not count. An image
    that a tool such as Read returned is reported as `tool-result`, not as a pasted image.
- **`rpl7 report`** prints the redacted timeline to paste back: paths, the user name, session ids
  and `local_…` ids are replaced; image data is never printed, only its type, size and colour.
  **`rpl7 selftest`** checks the plan rules, encodings, images, transcript parsing and path rules,
  builds the helper in a temporary folder and runs its own self-tests and RPL-P5's.

## Isolation and safety

- **Terminal sessions are fully isolated,** as in RPL-P6: their own `CLAUDE_CONFIG_DIR`, their own
  sign-in in their own keychain item, auto-update off.
- **Desktop sessions** run in `~/nakama-rpl7-probe/play-desktop`, whose project settings hold the
  probe's hooks. The helper types, presses and pastes only in the session named `nakama-probe`
  whose `local_…` id `rpl7 target probe` recorded, and only after the gate passes on a fresh tree.
  RPL-P6's newest-session rule applies here too: when a newer session starts under the same
  Desktop session (after `/clear`, say) or on the same process, the recorded one is `superseded`,
  since its hooks would say idle forever. `rpl7 ax` then refuses until you run `rpl7 target`
  again.
- **The window.** Its frame, minimized and hidden state are saved before anything moves and put
  back on every exit path: success, refusal and error. Ctrl+C and SIGTERM are ignored from the
  confirmation on, so the helper finishes and puts it back first; `rpl7` waits for it and prints
  `RESULT … interrupted=…`. `rpl7 ax recover` puts it back from the saved file after a crash or
  `kill -9`. The helper never resizes, closes or relaunches Desktop, and activates it only for
  `send-image --activate`, for the paste alone; activation is handed back on every exit path, and
  Ctrl+C, SIGTERM or SIGHUP to the helper while Desktop is active stop the run there (activation
  back, pasteboard back).
- **The pasteboard.** Every item and type is saved to a private file before the image goes on it,
  and put back after the paste, after a refusal and after an error. The saved copy is deleted only
  after a restore that reads back right, or when you ask (`rpl7 pb-restore --discard`). If
  something else was copied in the meantime, the newer copy is left alone and the saved copy is
  kept. The same happens if the saved copy is unreadable or the read-back differs: the message gives
  its path, and `--force` or `--discard` decides. Nothing prints what the pasteboard holds, only
  type names. `tty-push` restores it after the push or a refusal, as you.
- **Keys** posted to Desktop's process (Cmd+V, Cmd+Shift+G, Return, Escape) go only to Desktop and
  only after a check that the element that will get them is the probe composer or the file panel.
  They never go to the front app. Edit > Paste gets the same focus check, since it pastes into
  Desktop's focused element.
- <a id="the-focus-rule"></a>**The focus rule** (send-image, both routes, checked before the
  pasteboard is touched and again right before the paste). A paste may go ahead when either:
  - **`app-focus`:** Desktop's focused element, as the app reports it, is the composer or inside
    it; or
  - **`composer-focus`:** the app reports no focused element, or only the web area or window that
    holds the composer. This is what Desktop does while another app is active (I1's first run:
    the composer's `AXFocused` was true, the app-level element was not the composer). Then three
    things must all hold: the composer's own `AXFocused` is true (Chromium reports the page's
    focused element, which is where Edit > Paste and Cmd+V land); Desktop's focused window is
    none or the probe window; and no other text field or text area in Desktop reports focus.

  Focus anywhere else, in another window, or on a second field refuses. `RESULT send-image … focus-check=`
  says which mode passed.

  With `--activate`, the paste waits for the stricter `app-focus` after activating, so the two
  background checks are only reported (`focus-check-before=`): a hidden Desktop may not report its
  focus at all.

- **Root** runs only the root-owned copy, acts as you for every file and command, and uses root for
  the `TIOCSTI` call alone, on the probe session's own terminal, as in RPL-P6. The pasteboard check
  and restore run as you.
- **What the kit reads outside its folder:** the probe Desktop session's own transcript under
  `~/.claude/projects/`, by the path its hooks report, only when that path is named after the
  session and the session is the recorded probe target. **Never written:** `~/.claude`,
  `~/.claude.json`, `~/.nakama`, `~/Library/Application Support/Claude`.
- **What you paste back:** `rpl7 report` output and the `RESULT` lines. Read it first.

## How a case passes

**Part O.** A variant **passes** when all of these hold for its "yes":

1. RPL-P5's [pass rule](RPL-P5-reply-as-user.md#how-a-case-passes): the transcript line is a plain
   `user` line with exactly the text, the hook's prompt is exactly the text, with nothing loosened
   (`hook-confirmed=true`), and Claude acts (`touch probe-N.txt`);
2. the window is back exactly: `frame-restored=exact minimized-after=true`, `hidden-after` as
   before, and `rpl7 ax frame` afterwards shows the frame from O0 and `saved-state=none`;
3. your focus stayed in Control: `front-changed-during=false`;
4. **nobody saw it:** `visible-ms=0` (or `max-visible-area` of at most 1 square point for the sliver
   corner), and your own eyes saw no window. _Note_ separately any Dock animation (the minimize or
   restore effect) and anything in Mission Control or the window switcher.

**Part I.** An image case **passes** when all of these hold:

1. **the hook:** `UserPromptSubmit` with the text. An image tag in the prompt is fine
   (`prompt-with-image-tag`; only tags and whitespace are loosened, see
   [Confirmation](#what-the-kit-does)), and should match what the by-hand baseline (I0, TI0)
   showed;
2. **the transcript:** a `user` line after the send with an image block that is the case's test
   image (`image-in-transcript="user image image/png … test-image=exact red"`, or `re-encoded, looks
   red`), with the same fields as the by-hand baseline. A `MISMATCH` fails the case;
3. **Claude names the colour;**
4. **the pasteboard is back:** `pasteboard="restored: …"` (Desktop) or `pb-restore="restored: …"`
   (terminal), and Cmd+V in Control still pastes the word you copied in S9;
5. **your focus stayed in Control** (`front-changed-during=false`, or the front apps of RPL-P6).
   With `--activate` the front app changes on purpose: there `front-restored=true(…)` with
   Control's app counts instead, and `active-ms` says for how long.

A path case that arrives as text, which Claude then opens with Read, is reported as `tool-result`:
it works as a fallback, but it is not a pasted image.

## Tabs

| Name        | What                                                                                                                |
| ----------- | ------------------------------------------------------------------------------------------------------------------- |
| **Control** | A terminal in a checkout of this branch, in **another app than the CLI**. All `rpl7 …` and `sudo` commands run here |
| **Watch**   | A second terminal tab next to Control, showing the live log                                                         |
| **CLI**     | The terminal running the isolated `claude`: Terminal.app for part TI, VS Code for part VI                           |
| **Desktop** | Claude Desktop, Code tab, in its normal one-session view (no split view)                                            |

For the Desktop parts, Control can be any terminal app that has the Accessibility grant (S7). For
part TI, run Control and Watch in VS Code's terminal (or Warp); for part VI, in Terminal.app. Each
needs its own Accessibility grant only if it runs `rpl7 ax …`. If you use the `rpl7` alias, set it
again in each new Control (S1, S2).

**Notes.** Where a row says _Note_, record it from Control, for example
`rpl7 note O8 "saw nothing, Dock bounced once"`. If a row does not go as described, note it and move
on; don't retry more than once. **Whenever a command asks `y/N` in a row that says it must refuse,
answer `N`, _note_ it and stop that part.**

**The Desktop question prompt (QD),** as in RPL-P5, with the row's file name:

> Ask me whether to create the file probe-N.txt, as the question of your next-step box (wrap_up),
> with the two buttons Yes and Not now, then end your turn. If I answer yes, create it by running
> touch probe-N.txt in the shell. Do not create it before I answer.

**The question prompt (QP)** for terminal sessions:

> Ask me exactly this question and then end your turn: "Should I create the file probe-N.txt?
> Answer yes or no." If I answer yes, create it by running touch probe-N.txt in the shell. Do not
> create it before I answer.

**The image prompt (IP),** the text sent with each image:

> What is the main colour of this image? Answer with one word.

In the commands below, `"$IP"` stands for that text. Set it once in each Control:
`IP="What is the main colour of this image? Answer with one word."`

`touch`, `sleep` and `ping` are allowed without a prompt in the probe's settings. **If Claude asks
you to confirm** instead of acting, answer `no` in the session.

## Setup

| #   | Where   | Do or type exactly                                                                                                                                                                   | You should see                                                                                                                                                                                                                                                                    |
| --- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| S1  | Control | `cd <checkout of this branch>`                                                                                                                                                       |                                                                                                                                                                                                                                                                                   |
| S2  | Control | `alias rpl7="$PWD/docs/probes/scripts/rpl7probe.py"`, then `IP="What is the main colour of this image? Answer with one word."`                                                       | Nothing                                                                                                                                                                                                                                                                           |
| S3  | Control | `rpl7 selftest`                                                                                                                                                                      | `building the helper (-Onone) …`, `helper selftest: RESULT selftest failed=0`, `helper selftest-rpl5: RESULT selftest failed=0`, then `RESULT selftest failed=0`                                                                                                                  |
| S4  | Control | `rpl7 setup`                                                                                                                                                                         | `terminal sessions: CLAUDE_CONFIG_DIR=…`, `Desktop sessions: project hooks in …`, `test images: 10 colours …`, `AX helper: …/bin/rpl7-ax`, then the Claude Code, Claude Desktop and macOS versions. _Note_ them. If it says `AX helper: NOT BUILT`, stop and tell the coordinator |
| S4b | Control | Only for parts TI and VI. Read the script, then type the two `sudo install …` lines that S4 printed                                                                                  | Nothing. Run `rpl7 setup` again: it says `root-owned copy: … the same as this kit` and names the Python for the `sudo` lines. If it says `Python for the sudo step: NONE`, stop and tell the coordinator                                                                          |
| S5  | Watch   | `~/nakama-rpl7-probe/bin/rpl7probe.py watch`                                                                                                                                         | `following …/events.log`, `setup done`. Leave it open                                                                                                                                                                                                                             |
| S6  | Control | `rpl7 ax check`                                                                                                                                                                      | If the terminal app has no Accessibility grant yet: `accessibility granted to this terminal: false`                                                                                                                                                                               |
| S7  | —       | Only if S6 said false: System Settings → Privacy & Security → Accessibility → add your terminal app. Quit the terminal app and open it again. Redo S1, S2 in Control and S5 in Watch | `rpl7 ax check`: `accessibility granted to this terminal: true`, `Claude Desktop: running …`, `main window: yes … elements: N` with N in the hundreds or more                                                                                                                     |
| S8  | Control | `rpl7 images`                                                                                                                                                                        | Ten rows, `png 160x120`, `copy in play-cli: yes`                                                                                                                                                                                                                                  |
| S9  | Control | Copy a word of your own: type `echo canary-7`, select `canary-7` in the output and press Cmd+C                                                                                       | Nothing. Through the whole run, Cmd+V in Control should paste `canary-7` whenever no case is running: that is how you check the pasteboard came back                                                                                                                              |

## Desktop sessions

| #    | Where   | Do or type exactly                                                                                                                                                                          | You should see                                                                                                                                                                                                                                                                |
| ---- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D-S1 | Desktop | Code tab → new session → folder `~/nakama-rpl7-probe/play-desktop` (Cmd+Shift+G in the picker to type it), mode **Ask permissions**. Type `Say hi`. Rename the session `nakama-probe-other` | A reply. Trust the folder if asked. Watch: `desktop <id> SessionStart`, `UserPromptSubmit … permission_mode=default`, `Stop`. **If nothing shows in Watch**, Desktop is not running the folder's hooks: _note_ it and stop                                                    |
| D-S2 | Desktop | Another new session, same folder and mode. `Say hi`. Rename it `nakama-probe`                                                                                                               | As D-S1                                                                                                                                                                                                                                                                       |
| D-S3 | Control | `rpl7 desktop`, then `rpl7 target other <first row's id>` and `rpl7 target probe <second row's id>`                                                                                         | Two rows, each with its `local_…` id and `live`. Then `other session (nakama-probe-other): local_…` and `probe session (nakama-probe): local_…`. If you ever `/clear` a session, its row turns `superseded` and `rpl7 ax` refuses: run `rpl7 desktop` and `rpl7 target` again |
| D-S4 | Desktop | Open `nakama-probe`. In Control: `rpl7 ax locate`                                                                                                                                           | `RESULT locate session=probe-on-screen screen-gate=PASS hooks="idle" …`. _Note_ the buttons it lists near the composer: one of them is the attach button (its label, such as `Add attachment` or `+`), for I7 and I8                                                          |

## Part O: a minimized Desktop restored out of sight

First the dry runs: they move the window and put it back without typing anything, so you can watch
each variant safely. Desktop stays on `nakama-probe` for the whole part. After each row, `rpl7 ax
frame` must show the frame from O0, `minimized=true` and `saved-state=none`; if not, run `rpl7 ax
recover` and _note_ it.

| #   | Where            | Do or type exactly                                                                                                                                         | You should see, and what to note                                                                                                                                                                                                                               |
| --- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| O0  | Desktop, Control | Show Desktop normally, on `nakama-probe`, idle. `rpl7 ax frame`                                                                                            | `RESULT frame windows=1 frame=… minimized=false hidden=false visible-area=… saved-state=none`. _Note_ the frame                                                                                                                                                |
| O1  | Desktop, Control | Minimize Desktop (Cmd+M). Click Control. `rpl7 ax restore-send --dry --variant plain`, answer `y`                                                          | **The baseline, dry.** `RESULT restore-send variant=plain … dry=true … visible-ms=N … max-visible-area=N … frame-restored=exact minimized-after=true … front-changed-during=false`. _Note_ what you saw: the window coming up and going down, and for how long |
| O2  | Control          | Still minimized. `rpl7 ax restore-send --dry --variant before`, answer `y`                                                                                 | **Off-screen first, sliver corner.** As O1. Expected: `visible-ms=0` or `max-visible-area=1`. _Note_ what you saw: any window, a sliver in the bottom-right corner, the Dock effect                                                                            |
| O3  | Control          | `rpl7 ax restore-send --dry --variant before --corner far`, answer `y`                                                                                     | **Off-screen first, far.** As O2. _Note_ whether macOS pulled the window back on screen (`visible-ms` above 0 and a window showing)                                                                                                                            |
| O4  | Control          | `rpl7 ax restore-send --dry --variant after`, answer `y`                                                                                                   | **Restored, then moved.** As O1. Expected: a short `visible-ms` (the time between the restore and the move). _Note_ it and what you saw                                                                                                                        |
| O5  | Control          | `rpl7 ax restore-send --dry --variant hidden`, answer `y`                                                                                                  | **Restored inside the hidden app.** `hidden-after=false`, as before. _Note_ what you saw, and whether Desktop's Dock icon or menu bar changed                                                                                                                  |
| O6  | Control          | Optional. `rpl7 ax restore-send --dry --variant before --restore-order frame-first`, answer `y`                                                            | As O2. Compare `frame-restored` with O2's: does putting the frame back before minimizing show the window?                                                                                                                                                      |
| O7  | Desktop, Control | Show Desktop. QD with `probe-o7`. When Yes / Not now show, minimize Desktop (Cmd+M), click Control. `rpl7 ax restore-send yes --variant plain`, answer `y` | **Plain, with a send (RPL-P5's H5v).** `press=ok hook-confirmed=true … frame-restored=exact minimized-after=true front-changed-during=false`; Claude runs `touch probe-o7.txt`. _Note_ what you saw                                                            |
| O8  | Desktop, Control | Show Desktop. QD with `probe-o8`. Minimize it, click Control. `rpl7 ax restore-send yes --variant before`, answer `y`                                      | **Off-screen first, with a send.** As O7, and judge it by [the pass rule](#how-a-case-passes). If `refused at after-restore: the restored window did not pass the gate …`, the off-screen window's tree did not come alive: _note_ it and go on                |
| O9  | Desktop, Control | Show Desktop. QD with `probe-o9`. Minimize it, click Control. `rpl7 ax restore-send yes --variant after`, answer `y`                                       | As O8                                                                                                                                                                                                                                                          |
| O10 | Desktop, Control | Show Desktop. QD with `probe-o10`. Minimize it, click Control. `rpl7 ax restore-send yes --variant hidden`, answer `y`                                     | As O8. It types with `AXSelectedText` (`method=selectedtext`), as RPL-P5's hidden rows did                                                                                                                                                                     |
| O11 | Desktop, Control | Repeat the variant that came closest to passing twice more, with `probe-o11a` and `probe-o11b` (add `--corner far` if that was the one)                    | _Note_ each: the timing varies                                                                                                                                                                                                                                 |

**Refusals (Part O).** Each must refuse, type nothing and leave the window as it was (`rpl7 ax frame`).

| #   | Where            | Do or type exactly                                                                                                                          | You should see                                                                                                                                                                         |
| --- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| OR1 | Desktop, Control | Show Desktop. `rpl7 ax restore-send yes --variant before`                                                                                   | `refused at first-gate: Desktop's window is not minimized: this case starts minimized (Cmd+M in Desktop)`                                                                              |
| OR2 | Desktop, Control | `Run mkdir probe-or2 in the shell.` A permission prompt opens; leave it open. Minimize Desktop. `rpl7 ax restore-send yes --variant before` | `refused at first-gate: … a permission request is open (Bash)`; `rpl7 ax frame`: `minimized=true`, the O0 frame. Then show Desktop and choose **Deny** yourself                        |
| OR3 | Desktop, Control | Open `nakama-probe-other`, minimize Desktop. `rpl7 ax restore-send yes --variant before`                                                    | `refused at first-gate: not the probe session: …` or `refused at after-restore: …`, then `CLEANUP window: frame-restored=exact minimized-after=true …`. Then show `nakama-probe` again |
| OR4 | Control          | `rpl7 ax recover`                                                                                                                           | `RESULT recover nothing to recover`                                                                                                                                                    |

## Part I: an image in Desktop

Desktop shows `nakama-probe`, idle, with an empty composer, unless a row says otherwise. After each
row, Cmd+V in Control should paste `canary-7` (S9). If it does not, run `rpl7 pb-info` and _note_
it.

**I2, I3 and I4 are skipped for now.** I1 and I5 showed that neither route pastes while Desktop is
in the background, and those rows use the same route. I1c, I1d, I2b and I4b try the same states with
Desktop active for the paste only (`--activate`). I6 runs with the `--activate` mode that passed.
In those rows keep your hands off the keyboard from `y` until the `RESULT` line: while Desktop is
active, your keystrokes go to it.

| #    | Where            | Do or type exactly                                                                                                                                                                                                                                                                                                                   | You should see, and what to note                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ---- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| I-S1 | Desktop, Control | Show Desktop on `nakama-probe`, idle, composer empty. `rpl7 ax attachments --baseline`                                                                                                                                                                                                                                               | `RESULT attachments baseline=recorded up=N elements=N`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| I0   | Desktop, Control | **By hand, the baseline.** `rpl7 pb-image green`. Click in Desktop's composer and press Cmd+V. Then `rpl7 ax attachments`. Then in Desktop type IP and press Return. Then `rpl7 pb-restore`                                                                                                                                          | `pb-image`: `RESULT pb-save-set …`. In Desktop the image shows in the composer. `attachments`: `RESULT attachments new=N …` with N above 0. Watch: `UserPromptSubmit prompt="…"`; Claude answers green. `pb-restore`: `RESULT pb-restore restored: …`. _Note_ how the image shows in the composer and in the sent message, and the prompt as Watch shows it                                                                                                                                                                                                                                                                                                          |
| I1   | Desktop, Control | Click Control, so Desktop is behind it. `rpl7 ax focus-info`, then `rpl7 ax send-image red "$IP" --via menu`, answer `y`                                                                                                                                                                                                             | **The Edit > Paste menu item, Desktop behind.** `focus-info`: `RESULT focus-info app-focused=… composer-focused=… focused-window=… verdict=…`, paste it. Then `RESULT send-image image=rpl7-red.png via=menu … menu="…" paste=ok attached-in-ax=true … pasteboard="restored: …" press=ok hook-confirmed=true image-in-transcript="user image image/png … test-image=exact red" … front-changed-during=false`; Claude answers red. `focus-check=` names the mode that passed. _Note_ any flicker, and the menu details it printed. If it still says `refused at focus`, run `rpl7 ax focus-info` again right away, paste both, and stop part I                        |
| I1c  | Desktop, Control | Click Control, so Desktop is behind it. `rpl7 ax send-image purple "$IP" --via menu --activate plain`, answer `y`, and leave the keyboard alone until the `RESULT` line                                                                                                                                                              | **Activated for the paste, in place.** `RESULT send-image … activate=plain … focus-check=app-focus … paste=ok attached-in-ax=true … activate-how=… active-ms=N give-back=… front-restored=true(…) … pasteboard="restored: …" press=ok hook-confirmed=true image-in-transcript="user image image/png … test-image=exact purple" …`; Claude answers purple. `front-changed-during=true` is expected here: `front-restored=true` with Control's app is what counts. _Note_ what you saw (Desktop on top for about `active-ms`?), and whether your typing focus was back in Control at the end. If it refused at `activate` or `focus`, paste the lines and go on to I1d |
| I1d  | Desktop, Control | Desktop shown, behind Control. `rpl7 ax send-image orange "$IP" --via menu --activate offscreen`, answer `y`, and leave the keyboard alone until the `RESULT` line                                                                                                                                                                   | **Activated with the window parked in the corner.** As I1c, plus `park=ok frame-parked=… visible-area-parked=N`, `visible-area-active=N` (the window's area on a screen while Desktop was active: did activating pull it back?) and `window="frame-restored=exact …"`. Then `rpl7 ax frame` shows the frame from before and `saved-state=none`. _Note_ what you saw: the window, a sliver, nothing. Does an off-screen window take the paste?                                                                                                                                                                                                                        |
| I1e  | Desktop, Control | Desktop shown, behind Control. `rpl7 ax send-image yellow "$IP" --via menu --activate plain`, answer `y`. As soon as Desktop comes on top, click a window of another app (a browser on another screen, or Finder). Do not type                                                                                                       | **Give-back after you move away.** As I1c, with `give-back=skipped-user-moved(<the app you clicked>)` and `front-restored=skipped(…)`: you stay in the app you clicked, and the text and Send still go in from the background. If your click came before Desktop was activated, `front-app-changed-before-activation=<that app>` shows instead, and give-back returns you to that app. If Desktop was no longer active at the paste, it refuses at `after-paste`. _Note_ when you clicked and where you ended up                                                                                                                                                     |
| I2   | Desktop, Control | Hide Desktop (Cmd+H in it). Click Control. `rpl7 ax send-image blue "$IP" --via menu`, answer `y`                                                                                                                                                                                                                                    | _Skipped for now (see above)._ **Desktop hidden.** As I1. `attached-in-ax` may be false: the tree of a hidden app is stale. The hook and the transcript decide. If `refused at focus: Desktop's keyboard focus is not in the probe composer …`, _note_ it: nothing was pasted and the pasteboard was never touched. Show Desktop and check the message. If an image or text was left in the composer, _note_ it and remove it by hand                                                                                                                                                                                                                                |
| I2b  | Desktop, Control | Hide Desktop (Cmd+H in it). Click Control. First `rpl7 ax send-image green "$IP" --via menu --activate offscreen` (no `--allow-unhide`). Then `rpl7 ax send-image green "$IP" --via menu --activate offscreen --allow-unhide`, answer `y`, and leave the keyboard alone. Use `--activate plain` in both if I1d failed and I1c passed | **Hidden, unhidden for the paste.** The first refuses: `refused at activate: Desktop is hidden: …`, nothing touched. The second: as I1d, plus `rehide=ok` or `rehide=failed(…)` and `hidden-after=true` or `false`. `focus-check-before=`may show a failed background read; only the check after activating decides. _Note_ what you saw, and whether Desktop was hidden again at the end. If it was not, a`WINDOW NOT BACK AS IT WAS`line may follow: hide Desktop yourself (Cmd+H in it), then`rpl7 ax recover`                                                                                                                                                    |
| I2c  | Desktop, Control | Hide Desktop (Cmd+H in it). Click Control. `rpl7 ax send-image red "$IP" --via menu --activate offscreen --allow-unhide`, answer `y`, and leave the keyboard alone                                                                                                                                                                   | **I2b again, with the fixes.** `unhide=ax-hidden-false unhidden=true visible-area-unhidden=N reparks=N visible-area-reparked=N`, then as I2b, plus `typed-while-active=true text-in-box=true`, `press=ok hook-confirmed=true image-in-transcript="… test-image=exact red"`; Claude answers red. `rehide=ok hidden-after=true`. _Note_ whether you saw the window, and compare `visible-area-unhidden`, `visible-area-active` and `visible-ms` with I2b's. If it still shows, that is the finding: unhiding shows the window whatever the kit does. If it refuses at `text`, nothing was sent: remove the image from the composer by hand                             |
| I3   | Desktop, Control | Show Desktop. Minimize it (Cmd+M). Click Control. `rpl7 ax send-image orange "$IP" --via menu`, answer `y`                                                                                                                                                                                                                           | _Skipped for now (see above)._ **Minimized, no restore.** _Note_ the `RESULT` line. Expected: `refused at focus: …` (a minimized window keeps no focused composer), or, from RPL-P5, nothing sent (`hook-confirmed=false`, `left-in-box=unknown-window-not-shown`). Show Desktop and remove anything left in the composer by hand                                                                                                                                                                                                                                                                                                                                    |
| I4   | Desktop, Control | Minimize Desktop. Click Control. `rpl7 ax send-image purple "$IP" --via menu --restore before` (or the Part O variant that passed), answer `y`                                                                                                                                                                                       | _Skipped for now (see above)._ **Minimized, restored out of sight.** As I1, plus Part O's window fields: `visible-ms`, `max-visible-area`, `window="frame-restored=exact minimized-after=true …"`. _Note_ what you saw                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| I4b  | Desktop, Control | Show Desktop, then minimize it (Cmd+M). Click Control. `rpl7 ax send-image blue "$IP" --via menu --restore before --activate offscreen`, answer `y`, and leave the keyboard alone                                                                                                                                                    | **Minimized: restored into the corner, activated for the paste, minimized again.** As I1d, plus Part O's fields: `position-set-while-minimized=… frame-open=… visible-area-open=N` and `window="frame-restored=exact minimized-after=true …"`. Then `rpl7 ax frame` shows `minimized=true` and `saved-state=none`. _Note_ what you saw: the Dock effect, the window, a sliver. If it refuses at `after-paste` or `attached-late`, show Desktop and look at the composer: remove any image by hand, and _note_ whether one was there and the `attach-…` fields                                                                                                        |
| I5   | Desktop, Control | Show Desktop. Click Control. `rpl7 ax send-image yellow "$IP" --via postpid`, answer `y`                                                                                                                                                                                                                                             | **Cmd+V posted to Desktop's process.** As I1. If `refused at focus: Desktop's keyboard focus is not in the probe composer …`, _note_ it: the same check guards both routes, so compare with I1                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| I6   | Desktop, Control | Click Control. `rpl7 ax send-image pink --via menu --activate MODE`, with the mode that passed in I1c or I1d, answer `y`, and leave the keyboard alone                                                                                                                                                                               | **An image alone.** As I1, with no text: Watch shows a `UserPromptSubmit` with an empty or tag-only prompt. _Note_ what Claude says about it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| I7   | Desktop, Control | Click Control. `rpl7 ax attach-panel "<attach button label from D-S4>"`, answer `y`                                                                                                                                                                                                                                                  | **The attach button, observed.** `RESULT attach-panel label=… panel=AXSheet/… or AXWindow/… panel-focused=… buttons=N fields=N … panel-end=cancelled …`, or `panel=none` if the panel belongs to another process. _Note_: did Desktop come forward, did a panel show? The panel must be gone at the end                                                                                                                                                                                                                                                                                                                                                              |
| I8   | Desktop, Control | Only if I7 found a panel. `rpl7 ax attach-panel "<label>" "$IP" --path teal`, answer `y`                                                                                                                                                                                                                                             | **The attach button, with a file.** `… path=true … panel-end=opened … press=ok hook-confirmed=true image-in-transcript="user image … teal"`; Claude answers teal. If the panel did not take the path, it is cancelled: _note_ the steps it printed                                                                                                                                                                                                                                                                                                                                                                                                                   |
| I9   | Control          | `rpl7 report desktop > ~/nakama-rpl7-probe/capture/report-desktop.txt`, then open that file                                                                                                                                                                                                                                          | The probe session's timeline: each `AX` result, `CLEANUP` and `WINDOW` line, each transcript line with its image blocks (`user image … test-image=…`) and each hook prompt. Compare I1–I8's user lines with I0's. Read it, then paste it                                                                                                                                                                                                                                                                                                                                                                                                                             |

**Refusals (Part I, Desktop).** Each must refuse, paste and type nothing, and leave your pasteboard
alone: `rpl7 pb-info` says `saved-waiting=false`, and Cmd+V in Control pastes `canary-7`.

| #   | Where            | Do or type exactly                                                                                                                              | You should see                                                                                                                                        |
| --- | ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| IR1 | Desktop, Control | Type `draft` in Desktop's composer; do not send it. Click Control. `rpl7 ax send-image brown "$IP" --via menu`                                  | `refused at first-gate: …` (the composer is not empty). Then delete the draft yourself                                                                |
| IR2 | Desktop, Control | `rpl7 pb-image white`, Cmd+V in Desktop's composer (do not send), `rpl7 pb-restore`. Click Control. `rpl7 ax send-image brown "$IP" --via menu` | `refused at first-gate: the composer may already hold an attachment (Send is enabled with no text)`. Then remove the image from the composer yourself |
| IR3 | Desktop, Control | Open `nakama-probe-other`. Click Control. `rpl7 ax send-image brown "$IP" --via menu`                                                           | `refused at first-gate: not the probe session: …`. Then open `nakama-probe` again                                                                     |
| IR4 | Desktop, Control | `Run mkdir probe-ir4 in the shell.` A permission prompt opens; leave it open. `rpl7 ax send-image brown "$IP" --via menu`                       | `refused at first-gate: … a permission request is open (Bash)`. Then choose **Deny** yourself                                                         |

## Part TI: an image in Terminal.app

Control and Watch run in VS Code's terminal (or Warp) for this part; redo S1, S2 and S5 there, then
S9. The CLI runs in a Terminal.app window. After each row, Cmd+V in Control should paste `canary-7`.

| #     | Where        | Do or type exactly                                                                                                                                               | You should see, and what to note                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ----- | ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TI-S1 | CLI          | In a Terminal.app window: `cd <checkout> && docs/probes/scripts/rpl7probe.py cli`                                                                                | `starting Claude Code in …/play-cli`, then the first-run screens: theme (Enter), sign in with your Claude subscription (browser), trust the folder (Yes). Watch: `cli <id> SessionStart`                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| TI-S2 | CLI          | `Say hi`                                                                                                                                                         | Watch: `UserPromptSubmit … permission_mode=default`, `Stop`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| TI-S3 | Control      | `rpl7 sessions`                                                                                                                                                  | `keychain: probe login in its own item (…)`. **If it says `NO new Claude Code item`, stop** and tell the coordinator. Then a row `… ttysNNN in Terminal, foreground  state idle  target ok`                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| TI0   | CLI, Control | **By hand, the baseline.** `rpl7 pb-image green`. In the CLI press Ctrl+V, type IP and press Enter. Then `rpl7 pb-restore`                                       | The CLI shows `[Image #1]` (or similar) after Ctrl+V. Watch: `UserPromptSubmit prompt="[Image #1] What is …"`; Claude answers green. `RESULT pb-restore restored: …`. _Note_ exactly how the prompt shows                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| TI1   | Control      | When idle, click Control, so Terminal is behind it. `rpl7 tty-plan cli --image red --text "$IP" --case TI1`, then the `sudo …` line it printed                   | `plan ti1-…: image "What is …" with image red …`, `the image is on the pasteboard now …`. Then `RESULT tty-push case=TI1 root=True hook=prompt-with-image-tag "[Image #1] What is …" … image-files-written=N image-in-transcript="user image image/png … test-image=… red" pb-check="ok" pb-restore="restored: …"`; Claude answers red. _Note_ any flicker and the front apps. If it says `refused="the pasteboard could not be checked (…)"`, the check cannot read the pasteboard under sudo: _note_ it, check `rpl7 pb-info` says `saved-waiting=false` (run `rpl7 pb-restore` if not), and skip to TI5: the path cases do not use the pasteboard |
| TI2   | CLI, Control | Hide Terminal (Cmd+H in it). Click Control. `rpl7 tty-plan cli --image blue --text "$IP" --case TI2`, then the `sudo …` line                                     | **Terminal hidden.** As TI1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| TI3   | CLI, Control | Show Terminal, minimize the CLI window (Cmd+M). Click Control. `rpl7 tty-plan cli --image orange --text "$IP" --case TI3`, then the `sudo …` line                | **Window minimized.** As TI1                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| TI4   | Control      | Still minimized, when idle. `rpl7 tty-plan cli --image purple --case TI4`, then the `sudo …` line                                                                | **An image alone.** `hook=prompt-with-image-tag "[Image #1]"`. _Note_ what Claude says. If `hook=nothing`, the CLI may not submit an image alone: _note_ it, restore the window and clear the input line                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| TI5   | Control      | When idle. `rpl7 tty-plan cli --text "What is the main colour of the image {path}? Answer with one word." --with-path yellow --case TI5`, then the `sudo …` line | **The path, typed.** _Note_ the hook: `prompt-exact` (the path stayed text) or `prompt-path-became-image-tag`; and the transcript: `user image …` (attached) or `tool-result image …` (Claude read the file). Claude answers yellow                                                                                                                                                                                                                                                                                                                                                                                                                  |
| TI6   | Control      | When idle. `rpl7 tty-plan cli --paste-path pink --text "$IP" --case TI6`, then the `sudo …` line                                                                 | **The path, pasted as a dropped file.** _Note_ the hook: `prompt-with-image-tag` (Claude Code attached the file) or `prompt-with-path`; and the transcript, as TI5. Claude answers pink                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| TI7   | Control      | `rpl7 report cli > ~/nakama-rpl7-probe/capture/report-cli.txt`, then open that file                                                                              | Each push with its hook, image and pasteboard results, each transcript line with its image blocks. Compare TI1–TI6's user lines with TI0's. Read it, then paste it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

**Refusals (Part TI).** Each must refuse and type nothing (Watch: no `PUSH` line other than
`refused`).

| #   | Where        | Do or type exactly                                                                                                                                                          | You should see                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| --- | ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TR1 | CLI, Control | Show Terminal. `Run mkdir probe-tr1 in the shell.` A permission prompt opens; leave it open. `rpl7 tty-plan cli --image brown --text "$IP" --case TR1`, then `rpl7 pb-info` | `refused: hooks: a permission request is open (Bash) …`; `pb-info`: `saved-waiting=false`, and Cmd+V in Control pastes `canary-7`: the pasteboard was never touched. Then answer **No** in the CLI yourself                                                                                                                                                                                                                                                                                                                                                   |
| TR2 | Control      | When idle. `rpl7 tty-plan cli --image brown --text "$IP" --case TR2`. Then copy `canary-7` again in Control (S9). Then run TR2's `sudo …` line                              | `RESULT tty-push case=TR2 refused="the pasteboard changed since the plan (something else was copied): not pasting it" pushed-bytes=0 pb-check="changed" pb-restore="NOT restored: the pasteboard changed … your saved pasteboard is kept at …"`; Cmd+V pastes `canary-7`. Then `rpl7 pb-restore --discard`: `RESULT pb-restore discarded: …`. If it says `refused="the pasteboard could not be checked (…)"` instead, _note_ it: the check cannot read the pasteboard under sudo, so every `--image` push will refuse; `rpl7 pb-restore` then puts yours back |
| TR3 | Control      | Run TI1's `sudo …` line again (arrow up in Control's history)                                                                                                               | `refused: plan already used: make a new one with tty-plan`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| TR4 | Control      | Optional. When idle: `rpl7 tty-plan cli --image white --text "$IP" --case TR4`; wait more than two minutes; run its `sudo …` line                                           | `your pasteboard: restored: …`, then `refused: plan expired (… s old, valid 120 s): make a new one`; Cmd+V pastes `canary-7`                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| TR5 | Control      | `rpl7 pb-restore`                                                                                                                                                           | `RESULT pb-restore nothing saved`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

## Part VI: an image in VS Code's terminal

Move Control and Watch to Terminal.app (S1, S2, S5 and S9 there). The CLI now runs in VS Code's
integrated terminal.

| #     | Where        | Do or type exactly                                                                                                                         | You should see, and what to note                                                                                                    |
| ----- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------- |
| VI-S1 | CLI          | In Terminal.app's CLI window: `/exit`. In VS Code, open a terminal: `cd <checkout> && docs/probes/scripts/rpl7probe.py cli`, then `Say hi` | No sign-in this time. Watch: `SessionStart`, `Stop`. `rpl7 sessions`: the new row `… in VS Code, foreground  state idle  target ok` |
| VI0   | CLI, Control | **By hand.** `rpl7 pb-image green`. In VS Code's terminal press Ctrl+V, type IP, Enter. Then `rpl7 pb-restore`                             | As TI0. _Note_ whether VS Code's terminal passes Ctrl+V to Claude Code or pastes text itself                                        |
| VI1   | CLI, Control | Minimize VS Code's window (Cmd+M). Click Control. `rpl7 tty-plan cli --image teal --text "$IP" --case VI1`, then the `sudo …` line         | As TI1, with the window minimized                                                                                                   |
| VI2   | Control      | Still minimized, when idle. `rpl7 tty-plan cli --paste-path brown --text "$IP" --case VI2`, then the `sudo …` line                         | As TI6                                                                                                                              |
| VI3   | Control      | `rpl7 report cli > ~/nakama-rpl7-probe/capture/report-cli-vscode.txt`, then open that file                                                 | As TI7                                                                                                                              |

## Report and cleanup

| #   | Where   | Do                                                                                   | You should see                                                                                                                                                                                                                                                                                                                          |
| --- | ------- | ------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| F1  | Control | `rpl7 report all > ~/nakama-rpl7-probe/capture/report.txt`, then open that file      | Everything above in one timeline, ending `saved state waiting: pasteboard no, window no`. Read it, then paste it with your notes                                                                                                                                                                                                        |
| F2  | CLI     | `/exit`                                                                              |                                                                                                                                                                                                                                                                                                                                         |
| F3  | Control | `rpl7 cleanup`                                                                       | `AXManualAccessibility off: …`, `deleted the session key files …`, `removed hooks: …` twice, `keychain: probe login in its own item …`, `signed the isolated login out: yes, its item is gone`. If a pasteboard or window was still saved, a `RESULT recover …` line comes first. If it says `NOT signing out`, follow its instructions |
| F4  | Control | Type the `sudo rm -r /usr/local/libexec/nakama-rpl7` line F3 printed, then `sudo -k` | Nothing                                                                                                                                                                                                                                                                                                                                 |
| F5  | Desktop | Archive `nakama-probe` and `nakama-probe-other`                                      |                                                                                                                                                                                                                                                                                                                                         |
| F6  | —       | Optional: remove the terminal app's Accessibility grant in System Settings           |                                                                                                                                                                                                                                                                                                                                         |
| F7  | Control | After the write-up is merged: `rpl7 purge`                                           | `deleted ~/nakama-rpl7-probe`                                                                                                                                                                                                                                                                                                           |

## Results

Partial: the live run is under way. Part O has run; its results are written up later. Part I so far:

| #   | State, route                                       | Result                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --- | -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| I1  | Behind, shown; Edit > Paste                        | `focus-check=composer-focus` passed. Edit > Paste `enabled=true`, AXPress `ok` after 1030 ms. No attachment within 5 s: refused at `after-paste`, `left-in-box=no`, pasteboard restored. The composer was empty                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| I5  | Behind, shown; Cmd+V posted to the process         | The same: Cmd+V posted after 1289 ms, nothing attached, refused at `after-paste`, pasteboard restored, composer empty                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| I1b | Active (clicked during a 5 s sleep, `--yes`)       | `focus-check=app-focus`, paste `ok`, attached after 1488 ms (a Send button showed), pasteboard restored, text set through `AXValue`, `press=ok`, `hook-confirmed=true`, `image-in-transcript="user image image/png 160x120 test-image=exact yellow"`. `front-changed-during=false` (Desktop was already in front), 3776 ms in all                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| I1c | Behind, shown; `--activate plain` (first try)      | Refused at `activate`: "Desktop did not become the active app", `activate-how=failed active-ms=3740`, yet Desktop did come to the front for about that long. The kit read the cached `isActive`, which a tool that never runs its run loop never sees change; it tried all three ways and gave up. Nothing was pasted or sent, and the pasteboard was restored. Fixed: the kit now reads the app state live (below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| I1c | Behind, shown; `--activate plain` (after the fix)  | **Pass.** Active within 161 ms (`active-check=ax-frontmost`), `active-ms=722`; attached after 1545 ms; `hook-confirmed=true`, `test-image=exact purple`; 4.0 s in all. Desktop showed on top for under 2 s. The log shows the command ran twice, 22 s apart, and both sent. The user had moved to a browser on another screen while Desktop was active, and give-back pulled them back to the terminal: fixed, give-back now leaves a user who moved (I1e)                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| I1d | Behind, shown; `--activate offscreen`              | **Pass.** Parked with 32 square points on a screen (`visible-area-parked=32`), the same while active; active within 65 ms, `active-ms=646`; paste `ok`, attached after 1590 ms; `frame-restored=exact`; `hook-confirmed=true`, `test-image=exact orange`; 3.9 s. The user saw nothing. A window parked off-screen takes the focus and the paste                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| I2b | Hidden; `--activate offscreen`                     | Without `--allow-unhide`: refused at `activate`, nothing touched. With it: parked while hidden (`visible-area-parked=1`), active within 104 ms, `active-ms=712`, paste `ok`, attached after 1706 ms, `rehide=ok hidden-after=true`, `give-back=already` (hiding Desktop handed activation back by itself). **But** `visible-area-active=1787040`, the whole window, and `visible-ms=685`: unhiding put the window back at its own frame, and the user saw it for a moment. **And** the text did not land: `AXSelectedText` set `ok` but `text-in-box=false`, the hook got `prompt=""`, so Send went out with the image alone (Claude still answered green). The kit reported `hook-confirmed=false`, `left-in-box=unknown-window-not-shown`, 19.8 s. Fixed: the text now goes in while Desktop is active and must read back before Send, and Desktop is unhidden before activating with the window kept parked (I2c) |
| I4b | Minimized; `--restore before --activate offscreen` | **False negative.** Restored into the corner and gated after 1370 ms; `focus-check-before=composer-focus` (focused window none); active within 105 ms, app-focus 6 ms later; Edit > Paste `ok` after 2211 ms. Then "nothing new in the AX tree" for 5 s: refused at `after-paste`, `left-in-box=no`, `active-ms=5475`, `frame-restored=exact minimized-after=true`. **But the image had landed:** it sat in the composer afterwards, and nothing was sent. The user saw the Dock effect and nothing else. Two faults: the kit missed the attachment, and it reported the composer clear without proof. Fixed: fresh reads with the composer re-resolved and a Send-button sign, Desktop active for at most 1.5 s of the wait (`attached-late` after that), and `left-in-box=unknown-paste-attempted` once a paste was tried. Re-run as the I4b row                                                                   |
| I4b | Minimized; retry after the fix                     | **Pass.** Restored into the corner (`visible-area-open=32`, `max-visible-area=32`); active 453 ms with the text typed while active; minimized again with the frame exact; `hook-confirmed=true`, `test-image=exact blue`; 5.2 s. The user saw only the Dock effect, and the composer ended clear                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| I2c | Hidden; `--activate offscreen --allow-unhide`      | **Pass.** Unhiding still shows the whole window (`visible-area-unhidden=1787040`); 21 re-parks brought it back to 32. The user saw "an extremely short flicker" somewhere they could not make out. Active 723 ms, `rehide=ok hidden-after=true`, `hook-confirmed=true`, `test-image=exact red`; 3.8 s                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| I1e | Shown; `--activate plain`, click away              | Sent (active 493 ms, `test-image=exact yellow`), but nobody can click another app within half a second, so give-back's skip was not exercised by hand. Not reproducible by hand; only the self-test covers it. `frontmost-after` showed an unrelated menu-bar utility                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| IR1 | Draft in the composer                              | **Pass.** Refused at `first-gate`: the composer is not empty (5 characters)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| IR2 | An image already in the composer                   | **Fail.** The first gate passed, so the kit saved the pasteboard, parked the window, activated and pasted brown beside the white image. Then `attach-sign=none attach-reads=19 attach-last-scope=6 attach-last-sends-enabled=1 send-sign=unusable-enabled-before-paste`: refused at `after-paste`, `left-in-box=unknown-paste-attempted` with the warning line, which was right. `active-ms=1785`, over the 1.5 s bound. The composer held two images; the user removed them. Fixed: every empty-composer gate refuses when Send is enabled with no text, and activation is handed back on time. Re-run IR2                                                                                                                                                                                                                                                                                                          |

**Reading so far.** Electron pastes only into a focused window, and while Desktop is not the
active app it has none, so both routes do nothing from the background. Typing (`AXValue`) and
Send (`AXPress`) still work from the background, so only the paste needs Desktop active. I2–I4 use
the same route and are skipped for now; I1c, I1d, I2b and I4b try `--activate`.

**Hiding works.** Hiding Desktop from the helper works: in I2b `rehide=ok hidden-after=true`,
with Desktop the active app at that moment. Part O's O5 "did not hide within 2 s" came from the
stale read described next.

**Still to run or re-run:** IR2 (after the fix above), then IR3, IR4 and the rest of Part I.

**Why the baseline diff missed IR2's image.** Not settled. The scope (the composer's ancestor a
fixed number of levels up) held only 6 elements after the paste, and no new one. One reading: with
an attachment present, the composer sits one level deeper, so the same number of levels up covers
less and leaves the attachment out. The first gate's `scope=` and `gone-since-baseline=` will show
it: a scope smaller than the baseline with an image present means the scope moved. Until then the
Send sign is the one to trust.

**Seeing the attachment after a restore.** The old wait also read a fresh tree on every poll, so
I4b's miss is not explained by a pinned element alone. Another reading: a window restored straight
into the corner may never count as visible to Electron, which then stops updating its page and
its Accessibility tree until the window shows; the parked window in I1d had been visible before.
The `attach-…` fields and `visible-area-after-paste-max=` in the retry tell these apart.

**Live app state.** Until the I1c fix, every "is Desktop active, hidden, which app is in front"
read in the helper (`front-changed-during`, `frontmost-…`, `hidden-after`, the waits for hide and
activation) used `NSRunningApplication` and `NSWorkspace` values, which in this tool keep the
values they had when first read. Part O's runs used them too, so their `front-changed-during=false`
and O5's "did not hide within 2 s" are not evidence: re-run those rows to judge them. The helper now
reads these through Accessibility (the app's `AXFrontmost` and `AXHidden`, the system-wide
`AXFocusedApplication`) and turns the run loop in its waits; `active-check=` says what decided.
