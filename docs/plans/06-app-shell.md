# Plan 06: App shell

PRD: [06 App shell](../prd/06-app-shell.md)\
Milestone: [06 App shell](https://github.com/atlowChemi/nakama/milestone/6)

### SHL-1 · Status components and live times

- **Issue:** [#37](https://github.com/atlowChemi/nakama/issues/37)
- **Kind:** task
- **Stage:** M1
- **Blocked by:** FND-4
- **Build:** Shared status pill and dot components (Needs you solid amber, Working spinning blue ring,
  Idle hollow gray ring, Ended), and a relative-time component that ticks without re-rendering whole
  screens.
- **Touches:** `apps/desktop/src/components/status/**`, `apps/desktop/src/components/time/**`
- **Tests:** Grayscale snapshot shows distinct shapes; relative time updates on a fake clock; reduced
  motion stops the spinner.
- **Done when:** PRD 06 AC-8 passes.

### SHL-2 · Window shell, navigation and appearance

- **Issue:** [#38](https://github.com/atlowChemi/nakama/issues/38)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** FND-4
- **Build:** Sidebar with logo, Home, Summary, Agents, Usage, Stats, connected sources footer and
  Settings; collapse to an icon rail, persisted; routing with deep links; Settings › Appearance
  (Light, System, Dark) as designed; restore last screen.
- **Touches:** `apps/desktop/src/shell/**`, `apps/desktop/src/screens/settings/appearance*`
- **Tests:** Collapse and theme survive restart; deep link opens a session route; keyboard
  navigation through the sidebar.
- **Done when:** PRD 06 AC-5 passes and every screen route renders inside the shell.

### SHL-P1 · Probe: menu bar mode, Dock, login item and notifications

- **Issue:** [#39](https://github.com/atlowChemi/nakama/issues/39)
- **Kind:** probe
- **Stage:** M2
- **Blocked by:** FND-3
- **Build:** In the Tauri skeleton, test: tray icon with a template image and a count, accessory
  activation policy and showing the Dock icon only while the window is open, start at login, native
  notifications and click handling, in a development build and in an ad hoc signed build.
- **Touches:** `docs/probes/SHL-P1-menu-bar.md`
- **Tests:** Recorded results per build type.
- **Done when:** The write-up lists what works in development builds and what needs signing (feeding
  PKG-P1).

### SHL-3 · Menu bar agent

- **Issue:** [#40](https://github.com/atlowChemi/nakama/issues/40)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** SHL-P1, ING-4
- **Build:** Tray template icon from the Icon board with the Needs you count (hidden at zero);
  closing the window keeps the app running; Dock icon policy per the Q27 decision; Open Nakama and
  Quit; start at login, on after onboarding, toggle in Settings. As SHL-P1 found:
  - **Tray.** The count is the tray item's title (`set_title`; `None` at zero).
  - **Dock.** No Dock icon at launch: `LSUIElement` in `Info.plist`, and the accessory policy set
    on the `App` before `run()`, not in `setup()`. The Dock icon follows the window through
    `set_activation_policy`; `set_dock_visibility` drops a hide that comes within 1 s of a show.
  - **Close and quit.** Close hides the window. `RunEvent::Reopen` opens it; opening is idempotent,
    since a notification click also sends `Reopen`. State is flushed in `RunEvent::Exit`; ⌘Q per
    Q41.
  - **Login item.** `SMAppService.mainApp` through `objc2-service-management`, not
    `tauri-plugin-autostart`. The Settings toggle reads its `status()`, treats `notFound` as off,
    and does not call `unregister` then (it fails with "Operation not permitted"). The window at a
    login launch follows Q42.
  - **Bundle only.** Without an `.app` bundle (`pnpm tauri dev`) the login item is disabled with a
    note. Manual checks use `pnpm tauri build --debug --bundles app`.
  - **Built (SHL-3).** The login item is off until onboarding (M5) turns it on; until Settings
    (INS-7) exists, its commands (`login_item_status`, `login_item_register`,
    `login_item_unregister`, `login_item_open_settings`) have no caller. The menu bar menu also
    shows the app menu's Connect or Disconnect items until INS-7a removes them.
- **Touches:** `apps/desktop/src-tauri/src/tray*`, `apps/desktop/src-tauri/src/macos*` (the
  AppKit and ServiceManagement calls, which need `unsafe`), `apps/desktop/src-tauri/Info.plist`,
  `apps/desktop/src-tauri/Cargo.toml` (`tray-icon`), icon assets
- **Tests:** Count logic unit test (Idle never counts); manual checks recorded in the PR, from
  SHL-P1's maintainer steps M1, M2 and M4. SHL-P1 did not run a login launch, so the PR must: log
  out and in with the login item on (PRD 06 AC-2), and record the launch Apple event that Q42
  depends on.
- **Done when:** PRD 06 AC-1 to AC-3 pass.

### SHL-4 · Notifications

- **Issue:** [#41](https://github.com/atlowChemi/nakama/issues/41)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** SHL-3, HKH-3
- **Build:** Native notification once per attention when a session enters Needs you, naming the
  session and the ask; click opens the conversation route; ignored sessions never notify; denied
  permission shown in Settings. As SHL-P1 found:
  - **API.** Use `UNUserNotificationCenter` through `objc2-user-notifications`, not
    `tauri-plugin-notification`. The plugin uses the deprecated `NSUserNotification`, always reports
    permission as granted, loses clicks after a relaunch, and posts as Terminal in dev.
  - **Identifiers.** The request identifier is the attention id, so a repeat replaces instead of
    stacking. The thread identifier is the session id.
  - **Delegate.** Set it while the app launches, so a click that launches Nakama is delivered
    (SHL-P1: delivered 0.26 s after a relaunch).
  - **Clicks and actions.** A banner click opens the window on the session. The Allow once and Deny
    actions answer the permission without opening the window, since actions run in the background.
  - **Permission.** Do not rely on the system prompt: in SHL-P1's ad hoc build none appeared, and
    the request returned "Notifications are not allowed for this application" until notifications
    were turned on in System Settings. FR-8 reads `getNotificationSettings`; when the status is
    denied or still not determined after a request, Nakama explains it in the app with a button
    that opens System Settings › Notifications. The request comes when Q43 decides.
  - **Bundle only.** Without an `.app` bundle the notification center aborts the process, so it is
    skipped there.
  - **Built (SHL-4).** The rules follow Q55 and Q56's proposals: one notification per wait
    (session, agent, start), none for waits older than the app or started while the window has
    focus, and a closed wait's notification is withdrawn. Until onboarding (M5) asks (Q43),
    Settings › Notifications shows the permission with Turn on notifications and Open System
    Settings. The Allow once and Deny actions come with replies (PRD 09); until then a
    notification has only the click.
- **Touches:** `apps/desktop/src-tauri/src/notify*`, `apps/desktop/src/screens/settings/notifications*`
- **Tests:** Unit test: one notification per attention id across repeated events; none for Idle or
  ignored sessions.
- **Done when:** PRD 06 AC-4 passes.

### SHL-D1 · Design: menu bar popover and search palette

- **Issue:** [#42](https://github.com/atlowChemi/nakama/issues/42)
- **Kind:** design
- **Stage:** M2
- **Blocked by:** none
- **Build:** Add to the design canvas, in dark and light: the menu bar popover (Needs you list with
  inline actions and an empty state) and the ⌘K palette (results for sessions and projects, empty and
  no-match states).
- **Touches:** The design canvas
- **Tests:** None (design).
- **Done when:** The maintainer approves the boards.

### SHL-D2 · Design: Unread and tool labels

- **Issue:** [#135](https://github.com/atlowChemi/nakama/issues/135)
- **Kind:** design
- **Stage:** M2
- **Blocked by:** none
- **Build:** Add to the design canvas, in dark and light: how an Unread session looks (pill, dot shape
  that differs from the other statuses without relying on hue, ordering on Home, the Agents chip and
  "Mark as read"), and how a session's tool is labelled when it is not Claude Code.
- **Touches:** The design canvas
- **Tests:** None (design).
- **Done when:** The maintainer approves the design.

### SHL-5 · Menu bar popover

- **Issue:** [#43](https://github.com/atlowChemi/nakama/issues/43)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** SHL-D1, SHL-3
- **Build:** The popover as designed, listing Needs you sessions oldest first with project, launcher,
  wait and ask, and opening the window on a session. Actions appear disabled until RPL-2 and RPL-5.
  Implementation per the PRD 06 open option, decided in the PR with the maintainer. SHL-P1 showed a
  borderless webview window works with real clicks, with another app frontmost, on a second display
  and over a full-screen space:
  - Position it from the rect in the tray click event, not `tray.rect()`, which may describe
    another display's menu bar.
  - Hide on blur, but only after the popover has had focus once: a scripted show without a click
    was refused activation and lost focus at once.
  - **Built (SHL-5).** The webview window (`popover` in `tauri.conf.json`, page `popover.html`) is
    created hidden at launch, so its list is live before the first click. `popover.rs` routes
    clicks (left toggles; right shows the menu itself; Control-click shows it too), places the
    window from the click's rect on the display that holds it, sizes it to the height the page
    reports (`popover_resize`), and hides it on blur once focused; the click on the icon that took
    its focus does not reopen it. Its corners are rounded through `AppKit` (`macos.rs`), not the
    private API. Opening a session or Connect goes through `destination.rs`: the window opens and
    its page takes the destination (`take_destination`), on the event or as it starts. A
    notification click (SHL-4) opens its session the same way. Rows reuse
    HOM-3's `needOf`; generic parts are in `@nakama/ui` (`AttentionRow`, `PopoverPanel`, `Tag`,
    `CodeLine`, `useRovingFocus`, `useFitsOneLine`). The header counts sessions like the menu bar
    (Q57); a question without options has only Open (Q58).
- **V2 note (PRD 06 FR-5a):** The Needs you list (`NeedsPopover.vue` and its rows) is meant to be
  one component that V2's Home reuses, so it should not depend on the popover window: window size,
  focus and blur stay in `usePopover`, `usePopoverFocus` and `useContentHeight`. Moving the list to
  `@nakama/ui` waits until a second screen uses it; no new task.
- **Touches:** `apps/desktop/src/popover/**`, `apps/desktop/src-tauri/src/tray*`
- **Tests:** Component tests on fixture sessions; keyboard navigation inside the popover.
- **Done when:** The popover reflects Needs you sessions live.

### SHL-6 · ⌘K search

- **Issue:** [#44](https://github.com/atlowChemi/nakama/issues/44)
- **Kind:** task
- **Stage:** M5
- **Blocked by:** SHL-D1, SHL-2
- **Build:** The search palette over sessions (title, project, preview) and projects, opened by ⌘K and
  by Home's search field, scoped per the Q21 decision.
- **Touches:** `apps/desktop/src/search/**`
- **Tests:** Search ranking tests; keyboard-only open, choose and close.
- **Done when:** PRD 06 AC-6 passes.

### SHL-7 · Accessibility checks in CI

- **Issue:** [#45](https://github.com/atlowChemi/nakama/issues/45)
- **Kind:** task
- **Stage:** M5
- **Blocked by:** SHL-2
- **Build:** Automated axe checks for every screen in both themes, run in CI against fixture data, and
  a keyboard-path test per screen, using SHL-8's Storybook and WebKit runner.
- **Touches:** `apps/desktop/tests/a11y/**`, CI
- **Tests:** The checks themselves.
- **Done when:** PRD 06 AC-7 passes for every existing screen.

### SHL-8 · Component workbench: Storybook with WebKit tests

- **Issue:** [#154](https://github.com/atlowChemi/nakama/issues/154)
- **Kind:** task
- **Stage:** M2
- **Blocked by:** SHL-1
- **Build:** Storybook 10 with the Vue 3 and Vite framework, with stories for the SHL-1 status and
  time components in both themes (a toolbar switch using FND-4's theme mechanism).
  `@storybook/addon-vitest` runs every story as a Vitest test in browser mode through Playwright's
  **WebKit**, the engine behind the app's WKWebView. `@storybook/addon-a11y` runs axe on every story
  with `a11y: { test: 'error' }`, replacing the happy-dom axe helper for components. Screenshot tests
  of the status shapes replace SHL-1's declaration-based grayscale check. CI installs and caches
  Playwright's WebKit. From then on every new component ships with a story (`CONTRIBUTING.md`,
  `AGENTS.md`). Best landed before SHL-2 and HOM-2, so their components arrive with stories.
- **Touches:** `apps/desktop/.storybook/**`, `apps/desktop/src/**/*.stories.ts`,
  `apps/desktop/vitest.config.ts`, `apps/desktop/package.json`, `pnpm-workspace.yaml`,
  `.github/workflows/ci.yml`, `CONTRIBUTING.md`, `AGENTS.md`
- **Tests:** A story with a deliberate axe violation fails `pnpm test` (checked once, reverted); the
  status shapes' screenshots differ in grayscale; every story passes in WebKit in both themes.
- **Done when:** `pnpm verify` runs the story tests in WebKit locally and in CI, and the SHL-1
  components have stories.

## Follow-ups

- **Code theme picker (Shiki themes):** Settings › Appearance offers Shiki's bundled code themes as
  light and dark pairs, loaded on demand; the default stays the CSS-variables theme
  ([ADR 0003](../adr/0003-markdown-rendering.md#code-themes)).
