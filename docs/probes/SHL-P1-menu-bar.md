# SHL-P1: menu bar mode, Dock icon, login item and notifications

- **Date and versions:** 2026-11-30. macOS 26.4.1 on Apple Silicon, two 1× displays. Rust 1.98.0,
  Tauri 2.12.7 (tao 0.37.3), tauri-cli 2.12.6, `tauri-plugin-notification` 2.8.1 (notify-rust 4.19,
  mac-notification-sys 0.6.15), `tauri-plugin-autostart` 2.7.0 (auto-launch 0.6.0), objc2 0.6 with
  `objc2-app-kit`, `objc2-user-notifications` and `objc2-service-management` 0.3.2.
- **Issue:** [#39](https://github.com/atlowChemi/nakama/issues/39)
- **Question:** "In the Tauri skeleton, test: tray icon with a template image and a count, accessory
  activation policy and showing the Dock icon only while the window is open, start at login, native
  notifications and click handling, in a development build and in an ad hoc signed build." Done
  when "the write-up lists what works in development builds and what needs signing (feeding
  PKG-P1)".

## Setup

**Spike.** [`scripts/menu-bar-spike/`](scripts/menu-bar-spike/) is a minimal Tauri app, separate
from `apps/desktop` (its own Cargo workspace, a static page, no Vite). It has a tray icon (a
template image drawn in code) with an Open Nakama / Quit menu, a main window, and a borderless
popover window that a left click on the icon opens. The page's buttons call each check by hand.
`SPIKE_SELFTEST=1` runs a scripted pass and logs, after each step, what macOS reports: the
`NSApp.activationPolicy`, the Launch Services `ApplicationType` from `lsappinfo` (`Foreground` means
a Dock icon and a place in ⌘Tab; `UIElement` means neither), whether the app is frontmost, and
whether the window is visible. Its [README](scripts/menu-bar-spike/README.md) has the commands.

**Build types.**

- **Dev:** `cargo build` without `custom-protocol`, run from `target/debug`. This is what
  `pnpm tauri dev` runs: a bare executable, not an `.app` bundle.
- **Ad hoc:** `cargo build --release --features tauri/custom-protocol`, then
  `tauri bundle --bundles app` with `signingIdentity: "-"`. `codesign -dv` reports
  `Signature=adhoc`, `flags=0x10002(adhoc,runtime)`, no team. `spctl -a` rejects it, as expected for
  a build that is not notarized. It still launches, since a local build carries no quarantine flag.
  Built with and without `LSUIElement` in `Info.plist`.

A notarized Developer ID build was not possible here and is PKG-P1's job.

**Isolation.** Every run set `HOME`, `NAKAMA_DATA_DIR`, `NAKAMA_SOCKET` and `NAKAMA_INSTALLER_HOME`
to a temporary folder ([`run.sh`](scripts/menu-bar-spike/run.sh)). No system prompt was raised or
accepted:

- Notification permission was never requested.
- No login item was registered: the SMAppService register is left to the maintainer.
- The autostart plugin wrote its LaunchAgent only into the fake home.
- No system setting was changed.

The maintainer then ran the steps that need a person (M1 to M4, below) against the ad hoc bundle,
launched with a fake home. Their results are folded into the observations and checked against the
spike's log.

Launch-time behaviour was measured with
[`launch-type.sh`](scripts/menu-bar-spike/launch-type.sh), which launches the bundle through `open`
(Launch Services, as a login item or Finder does) and samples `ApplicationType` every few
milliseconds.

**Screenshots** (only the spike's own menu bar item and popover) and sanitized run logs are kept
outside the repository, in the session notes folder `shl-p1-screenshots/`.

## Observations

### Tray icon and count

- `TrayIconBuilder::icon_as_template(true)` with a black-on-clear 36×36 px image: macOS tints it
  with the menu bar, white on the tinted bar of this machine.
- The count is `TrayIcon::set_title`: text in the menu bar font beside the icon, tinted the same
  way. `set_title(None)` removes it, so the item is just the icon at zero.
- The item grows with the count: 34 px wide with no count, 48 px for one digit, 54 px for two (1×
  display). The neighbours shift when it changes.
- Both build types behave the same.
- Tauri exposes no attributed title, so monospaced digits or a coloured badge would need a rendered
  image. A coloured badge is not a template image, so it would lose the tinting. The plain title is
  the native look and what FR-4 asks for.
- `show_menu_on_left_click(false)` separates the two clicks: a left click reaches
  `on_tray_icon_event` (to open the popover), and a right click shows the native menu.

### Dock icon (activation policy)

Scripted pass, the same in both build types (`NSApp` policy / `ApplicationType` / frontmost):

| Step                                                                      | Policy      | Launch Services          | Front |
| ------------------------------------------------------------------------- | ----------- | ------------------------ | ----- |
| Window open at launch                                                     | regular     | Foreground               | yes   |
| `window.close()` → `CloseRequested`: `prevent_close`, `hide`, `Accessory` | accessory   | UIElement, process alive | no    |
| Open: `Regular`, `show`, `set_focus`                                      | regular     | Foreground               | yes   |
| Hide again                                                                | accessory   | UIElement                | no    |
| Open then hide 300 ms later, with `set_activation_policy`                 | accessory   | UIElement                | no    |
| Same with `set_dock_visibility(true/false)`                               | **regular** | **Foreground**           | no    |

- **Use `set_activation_policy`, not `set_dock_visibility`.**
  - `set_dock_visibility` calls `TransformProcessType`.
  - It ignores a hide that comes within 1 s of a show (tao's `DOCK_SHOW_TIMEOUT`, a workaround for
    duplicate Dock icons).
  - So opening and quickly closing the window leaves a Dock icon with no window.
  - `set_activation_policy` (`NSApp.setActivationPolicy`) had no such gap.
- **Launch.** A login item launch should not flash a Dock icon:

  | `LSUIElement` in `Info.plist` | `Accessory` set          | `ApplicationType` from launch                   |
  | ----------------------------- | ------------------------ | ----------------------------------------------- |
  | no                            | in `setup()`             | Foreground for about 0.25 s, then UIElement     |
  | no                            | `App` before `run()`     | Foreground for about 0.5 s, then UIElement      |
  | yes                           | in `setup()`             | UIElement, **Foreground for 0.16 s**, UIElement |
  | yes                           | **`App` before `run()`** | **UIElement throughout**                        |
  | yes                           | never (window at launch) | UIElement for 0.45 s, then Foreground           |
  - The flash in `setup()` with `LSUIElement` happens because tao applies the stored policy
    (Tauri's default, `Regular`) in `applicationDidFinishLaunching`, and `setup()` runs after that.
  - `App::set_activation_policy` called on the built `App` before `run()` stores `Accessory`, so
    tao applies that instead.
  - Without `LSUIElement` the process starts as a regular app, so a short Dock icon is unavoidable.
  - A dev build has no `Info.plist`, so it always starts with a Dock icon.

- **⌘Tab and Mission Control (M1, passed).** Foreground is what puts an app in the Dock and the
  ⌘Tab switcher; UIElement apps are in neither.
  - With the window open, the app showed in the Dock, ⌘Tab and Mission Control.
  - After closing the window with the red button, the Dock icon and the ⌘Tab entry were gone, and
    the menu bar icon stayed.
  - Reopened from the menu bar icon, the app's menus showed at the top left straight away, with no
    need to switch to another app and back.

### Close, quit and reopen

- **Close hides.** `WindowEvent::CloseRequested` with `api.prevent_close()` then `hide()`: the
  process keeps running in the menu bar (verified in both build types).
- **Quit from the menu.** `app.exit(0)` gives `RunEvent::ExitRequested { code: Some(0) }`, then
  `RunEvent::Exit`.
- **⌘Q, the Dock's Quit, and logout cannot be intercepted.**
  - All three end in `NSApp terminate:`: the default app menu's Quit item, the Dock's Quit, and the
    quit Apple event that logout and shutdown send.
  - In the spike, `terminate:` went straight to `RunEvent::Exit` with no `ExitRequested`, so
    `prevent_exit()` never had a chance.
  - tao implements `applicationWillTerminate:` but not `applicationShouldTerminate:`.
  - So ⌘Q quits Nakama even while it should keep running, unless the app menu's Quit item is
    replaced with a custom one. Even then, the Dock's Quit and logout still quit, as they should.
  - `RunEvent::Exit` is the place to flush state. See Q41.
- **Testing gotcha.** Calling `terminate:` from inside a `run_on_main_thread` closure deadlocked:
  `applicationWillTerminate:` re-enters tao's event handler, whose lock is already held. A real ⌘Q
  comes from AppKit's menu dispatch, outside that lock. The spike schedules it with
  `performSelector:withObject:afterDelay:`.
- **Reopen.** `RunEvent::Reopen` fires on a Dock icon click, or on launching the app again from
  Finder or Spotlight while it runs. The spike opens the window there.
  - It also fired (`has_visible_windows: true`) right after a notification banner click, a few
    milliseconds after the notification delegate had already opened the window (M3).
  - So opening the window has to be idempotent, and a `Reopen` must not undo or repeat a
    navigation the notification click just made.

### Popover (for SHL-5)

- **It works.** A second webview window with `decorations: false`, `alwaysOnTop`, `skipTaskbar`
  and `visibleOnAllWorkspaces` renders the shared web UI. It is placed from the click's rect:
  centred under the icon, 4 px below the menu bar. It has square corners and is opaque; a rounded,
  vibrant panel needs a transparent window (`macOSPrivateApi`) or window effects.
- **Position from the click.** `tray.rect()` is in physical pixels and describes the item on one
  display's menu bar. Across runs it came from different displays (x = 1785 and x = −775), so
  SHL-5 should position from the rect in the click event.
- **Focus: works with a real click (M2, passed).**
  - `set_focus()` is `makeKeyAndOrderFront` plus the deprecated `activateIgnoringOtherApps`.
  - In the scripted runs (no real click) activation was once refused: `Focused(false)` came 70 ms
    after showing, and the hide-on-blur rule closed the popover. That is macOS 14+'s cooperative
    activation refusing an activation no user input asked for.
  - With real clicks, the maintainer found all five cases worked: a left click opens the popover
    under the icon and it stays until a click elsewhere; it works with another app frontmost, on
    the second display, and over a full-screen space; a right click shows Open Nakama and Quit.
  - SHL-5 can keep the plain webview window with hide on blur. Hiding on blur only after the
    popover has had focus once costs little and guards against the refused case.
    A non-activating `NSPanel` (the `tauri-nspanel` crate, 2.1.1) is not needed for this.

### Start at login

|                      | `tauri-plugin-autostart` (LaunchAgent)                                                                                                                                                                   | `SMAppService.mainApp` (direct)                                                                     |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| What it does         | Writes `~/Library/LaunchAgents/<name>.plist`: `Label` is the app name (not reverse-DNS), empty `AssociatedBundleIdentifiers`, the absolute executable path, `RunAtLoad`. Takes effect at the next login. | Registers the bundle with the system; it is listed under Open at Login.                             |
| Dev build            | Works (the plist points into `target/debug`), verified in the fake home.                                                                                                                                 | `status` is `notFound`.                                                                             |
| Ad hoc bundle        | Same.                                                                                                                                                                                                    | `notFound` before registering; `register` → `enabled`, listed; `unregister` → `notRegistered` (M4). |
| How it launches      | launchd runs the executable: no Apple event, but arguments (`--autostart`) can tell a login launch apart.                                                                                                | Through Launch Services; a login launch should carry `oapp` with `lgit` (not verified, see M4).     |
| App moved or updated | The path in the plist goes stale.                                                                                                                                                                        | Follows the bundle.                                                                                 |
| Settings toggle      | "Enabled" means the file exists.                                                                                                                                                                         | `status()` reports enabled, requires approval, or not registered: FR-3's toggle can show the truth. |

- **Plugin limits.**
  - The plugin's 2.7.0 API offers only `LaunchAgent` and `AppleScript`, although its auto-launch
    0.6 dependency already has an SMAppService mode.
  - `AppleScript` drives System Events, which raises an Automation permission prompt.
  - The LaunchAgent mode creates `~/Library/LaunchAgents` with a non-recursive `create_dir`: with a
    fake home that had no `Library`, `enable` failed with "No such file or directory". Real homes
    have `Library`.
- **SMAppService in the ad hoc bundle (M4, partly run).** From a copy in `~/Applications`:
  - `register` returned no error and `status: enabled`. MenuBarSpike was listed under Login Items,
    and macOS showed its own "Login item added" notification. No approval was needed.
  - `unregister` returned `status: notRegistered`, and the entry was gone.
  - `unregister` before any registration, while the status was `notFound`, failed with
    `SMAppServiceErrorDomain` code 1, "Operation not permitted". The Settings toggle must treat
    `notFound` as "off" and not call `unregister` then.
  - Not run: the maintainer did not log out, so the login launch itself (PRD 06 AC-2), and the
    Apple event it carries, are still unverified.
- **Launch Apple event.** A manual launch through `open` or Finder logged event `oapp` with `prdt`
  empty. A launch from a notification click logged `oapp` with `prdt` `ilpb` (M3). So the launch
  reason is visible in the event; whether a login launch carries `lgit` is the open part of M4.

### Notifications

**`tauri-plugin-notification` 2.8.1 on macOS** (read from its source, and from its behaviour in
the spike's dev build):

- **Deprecated API.** It goes through notify-rust and mac-notification-sys to
  `NSUserNotificationCenter` (deprecated since macOS 11), with a swizzled bundle identifier.
- **Dev builds** (`tauri::is_dev()`) post as `com.apple.Terminal`.
- **Permission.** `permission_state()` and `request_permission()` always return `Granted`, without
  asking. FR-8 (Settings shows denied permission) cannot be built on it.
- **Clicks and actions** are reported by a thread that waits on each notification while the
  process lives. A click after a relaunch (from Notification Center) reports nothing. Two or more
  actions become an "Options" menu, and actions are told apart by their title.

**`UNUserNotificationCenter` directly** (`objc2-user-notifications`, already in `Cargo.lock`
through Tauri's dependencies):

- **Dev build: unusable.** `currentNotificationCenter` raises `NSInternalInconsistencyException`
  ("bundleProxyForCurrentProcess is nil: mainBundle.bundleURL …/target/debug/") and the process
  aborts (exit 134). Code must check that the main bundle path ends in `.app` before touching it.
  `pnpm tauri dev` cannot exercise notifications.
- **Ad hoc bundle: works once notifications are allowed, but the permission prompt never
  appeared.**
  - The delegate and a `needs-you` category (Allow once, Deny) install.
  - `getNotificationSettings` returns `notDetermined` without a prompt.
  - `addNotificationRequest` while `notDetermined` returns no error, shows nothing, and leaves the
    status at `notDetermined` (no prompt raised).
  - **Permission (M3).** `requestAuthorizationWithOptions` raised no Allow / Don't Allow dialog. It
    returned `granted: false` with `UNErrorDomain` code 1, "Notifications are not allowed for this
    application". The maintainer then turned notifications on for MenuBarSpike in System Settings ›
    Notifications by hand, and every send after that was delivered. Requests made after that, in a
    relaunched process, still returned the same error. The likely cause is the ad hoc signature
    (no Team ID); PKG-P1 rechecks it in a Developer ID build.
  - **Banner click (M3).** The delegate got `com.apple.UNNotificationDefaultActionIdentifier` for
    `session-a:attention-1`, and the window opened on that session. A `Reopen` event followed
    (see Close, quit and reopen).
  - **Actions (M3).** Allow once arrived as action `allow`, and Deny as `deny`. In the spike both
    also opened the window, because the delegate opens it for every response.
  - **Repeats (M3).** Sending to session-a twice left one notification in Notification Center: the
    same request identifier replaces the previous one.
  - **Click after Quit (M3).** Clicking a notification after quitting relaunched the app. The new
    process got the response 0.26 s after launch (the delegate is installed in `setup()`, at
    0.26 s), and its launch Apple event was `oapp` with `prdt` `ilpb`.
  - `willPresent` was called for every send while the window was in front, and the banner showed.
- **Spike design, for SHL-4.**
  - The request identifier is the attention id, so adding the same id again replaces the
    notification instead of stacking a second one.
  - The thread identifier is the session id, which groups a session's notifications.
  - `willPresent` shows the banner even while Nakama is frontmost.
  - `didReceive` opens the window and emits the session route. For SHL-4 this should hold only for
    the default action (a banner click). Allow once and Deny are answered without opening the
    window, since notification actions are meant to run in the background (a design decision for
    SHL-4).
  - **Permission handling.** Nakama cannot rely on the system prompt appearing. It reads
    `getNotificationSettings`; when the status is denied or still not determined after a request,
    it shows an in-app explanation with a button that opens System Settings › Notifications.

### What works where

| Check                                     | Dev (`tauri dev`)    | Ad hoc bundle                                                               | Needs Developer ID / notarization (PKG-P1)                                                     |
| ----------------------------------------- | -------------------- | --------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| Template tray icon, count, menu           | works                | works                                                                       | no                                                                                             |
| Dock policy switching, hide on close      | works                | works; Dock, ⌘Tab, Mission Control, menus (M1)                              | no                                                                                             |
| No Dock icon at launch (`LSUIElement`)    | no (no `Info.plist`) | works                                                                       | no                                                                                             |
| Popover window                            | works                | works with real clicks, all displays and spaces (M2)                        | no                                                                                             |
| Login item, LaunchAgent plugin            | works (stale path)   | works                                                                       | Background Items attribution shows a developer only with a Team ID                             |
| Login item, SMAppService                  | no (`notFound`)      | register and unregister work (M4); login launch not verified                | Login Items attribution; whether ad hoc rebuilds leave duplicate entries                       |
| Notifications, `UNUserNotificationCenter` | no (aborts)          | delivery, clicks, actions, replace, relaunch work once allowed by hand (M3) | whether the permission prompt appears (it did not ad hoc); whether permission survives updates |
| Notifications, plugin                     | posts as Terminal    | not tried (M5 skipped)                                                      | —                                                                                              |
| Gatekeeper                                | —                    | rejected (runs locally)                                                     | yes, for any downloaded build                                                                  |

## Maintainer steps and results

These raise system dialogs or change login items, so they were left out of the scripted runs and
run by the maintainer. Build the spike first (see its README), then launch it with a fake home, so
the autostart plugin's buttons cannot touch the real `~/Library/LaunchAgents`:

```bash
T=$(mktemp -d) && mkdir -p "$T/Library" && open -n --env HOME="$T" --env SPIKE_INITIAL_POLICY=accessory ~/Documents/repos/nakama-shl-p1/docs/probes/scripts/menu-bar-spike/target/release/bundle/macos/MenuBarSpike.app
```

The log is in `$TMPDIR/menu-bar-spike.log`, and each line starts with the pid.

- **M1 · Dock, ⌘Tab, Mission Control: passed.**
  - With the window open: the Dock icon shows, ⌘Tab lists MenuBarSpike, Mission Control shows the
    window, and the app's menus show in the menu bar.
  - Close it with the red button: the Dock icon goes, ⌘Tab no longer lists it, and the menu bar
    icon stays.
  - Reopen it from the menu bar icon: the app's menus appear straight away.
- **M2 · Popover: passed, all five.**
  - A left click on the icon opens the popover under it, and it stays until a click elsewhere.
  - It works with another app frontmost, on the second display, and over a full-screen space.
  - A right click shows Open Nakama and Quit.
- **M3 · Notifications: delivery and clicks passed; the permission prompt did not appear.**
  - "UN request permission" raised no dialog and returned `UNErrorDomain` code 1. Notifications
    were turned on by hand in System Settings › Notifications; after that every send was
    delivered.
  - Clicking a banner opened the window on `session-a:attention-1`, followed by a `Reopen` event.
  - Allow once and Deny were logged as `allow` and `deny`; both opened the window.
  - Sending session-a twice left a single notification in Notification Center.
  - After Quit, clicking a notification relaunched the spike, which got the response 0.26 s after
    launch, with launch event `oapp` / `prdt ilpb`.
  - Afterwards, remove MenuBarSpike in System Settings › Notifications.
- **M4 · Login item, SMAppService: register and unregister passed; the login launch was not run.**
  - From a copy in `~/Applications`: "SMAppService register" gave `enabled`, System Settings ›
    General › Login Items & Extensions listed MenuBarSpike, and macOS showed "Login item added".
  - "SMAppService unregister" gave `notRegistered`, and the entry was gone. Unregister while
    `notFound` fails with "Operation not permitted".
  - Not run: log out and in (PRD 06 AC-2), and the Apple event of a login launch. This moves to
    SHL-3's manual verification.
- **M5 · Plugin notification: skipped.** The write-up already recommends `UNUserNotificationCenter`
  over the plugin.

## Answer

Yes, with two direct macOS API calls.

- **Works the same in dev and ad hoc builds.** The menu bar item with a template icon and a count,
  the Dock icon only while the window is open, and closing the window to the menu bar all work with
  Tauri 2.12's own APIs. Two details matter: `set_activation_policy` (not `set_dock_visibility`),
  and `LSUIElement` plus `Accessory` set before `run()`. The maintainer confirmed the Dock, ⌘Tab,
  Mission Control and the popover by hand.
- **The official plugins do not fit.** For the login item, use `SMAppService` directly: the
  autostart plugin only offers a LaunchAgent or AppleScript. For notifications, use
  `UNUserNotificationCenter` directly: the notification plugin uses the deprecated
  `NSUserNotification`, always reports permission as granted, loses clicks after a relaunch, and
  posts as Terminal in dev. In the ad hoc bundle both direct APIs worked: register and unregister,
  and delivery, clicks, actions, replacement and a click that relaunches the app.
- **Both need an `.app` bundle.** They do not work in `pnpm tauri dev`, so SHL-3 and SHL-4 are
  developed and checked with `pnpm tauri build --debug --bundles app`.
- **Not settled here:**
  - ⌘Q always quits (Q41).
  - The login launch itself (PRD 06 AC-2) and whether its Apple event tells it apart (Q42): SHL-3's
    manual verification.
  - The notification permission prompt never appeared in the ad hoc build; whether it appears in a
    Developer ID build, and whether permission survives updates, is PKG-P1's.

## Consequences

- **SHL-3** ([#40](https://github.com/atlowChemi/nakama/issues/40)), plan updated in this PR:
  - **Dock icon.** `apps/desktop/src-tauri/Info.plist` with `LSUIElement` (Tauri merges it).
    Call `App::set_activation_policy(Accessory)` before `run()`, `Regular` when the window shows,
    and `Accessory` when it hides.
  - **Close and quit.** Close hides the window. `Reopen` opens it; opening is idempotent, since a
    notification click also sends `Reopen`. `Exit` flushes state.
  - **Login item.** `SMAppService.mainApp` through `objc2-service-management`; the Settings toggle
    reads `status()`, treats `notFound` as off, and never calls `unregister` then.
  - **Manual verification.** Log out and in with the login item on (PRD 06 AC-2), and record the
    launch Apple event, which Q42 depends on.
  - **Bundle only.** Without an `.app` bundle, both the login item and notifications are disabled
    with a note.
  - **Unsafe code.** The workspace denies `unsafe_code`, so the AppKit and ServiceManagement calls
    live in one small module that allows it.
  - **Open questions.** Q41 (⌘Q) and Q42 (the window at a login launch) join Q27.
- **SHL-4** ([#41](https://github.com/atlowChemi/nakama/issues/41)):
  - Use `UNUserNotificationCenter` through `objc2-user-notifications`, not
    `tauri-plugin-notification`.
  - The request identifier is the attention id. Set the delegate while launching.
  - A banner click opens the window on the session. The Allow once and Deny actions answer the
    permission without opening the window.
  - Do not rely on the permission prompt: FR-8 comes from `getNotificationSettings`, and when
    notifications are denied or still not determined after a request, Nakama explains it in the
    app with a button that opens System Settings › Notifications. When to request is Q43.
- **SHL-5** ([#43](https://github.com/atlowChemi/nakama/issues/43)): the webview popover works with
  real clicks, including over full-screen spaces and on a second display.
  - Position it from the click's rect.
  - Hide on blur, after the popover has had focus once.
  - Corners and vibrancy are a design detail for SHL-D1.
- **PKG-P1** ([#119](https://github.com/atlowChemi/nakama/issues/119)), to check in a Developer ID
  build: the last column of the table above, first of all whether the notification permission
  prompt appears.
- **Spec questions:** a probe note on Q27 (both options are feasible), and new Q41, Q42 and Q43.
