# PRD 06: App shell

## Goal

Nakama lives in the menu bar: it starts at login, shows how many sessions need you, notifies you when
one starts waiting, and opens a window with five screens and Settings. The shell sets the visual
language, theming, navigation, search and accessibility rules every screen inherits.

## User stories

- As a developer, Nakama is always running and out of my way: closing the window does not quit it,
  and it has no Dock icon while the window is closed.
- As a developer, the menu bar icon tells me how many sessions need me, and its popover lets me act on
  them without opening the window.
- As a developer, I get a native notification when a session starts needing me, and clicking it opens
  that session.
- As a developer, I move between Home, Summary, Agents, Usage, Stats and Settings from a sidebar I can
  collapse.
- As a developer, ⌘K finds a session or project.
- As a developer, I choose Light, Dark or System appearance.
- As a keyboard user, I can do everything without a mouse.

## Functional requirements

### Menu bar app

- **FR-1** The app keeps running when its window is closed; the menu bar menu has Open Nakama and
  Quit.
- **FR-2 Dock icon.** The spec says no Dock icon. The Icon board in the design shows the icon in the
  Dock only while the window is open, which is the usual pattern for menu bar apps with a window (it
  keeps ⌘Tab working). Proposed: follow the design; spec question Q27.
- **FR-3** Start at login, on by default after onboarding, with a toggle in Settings.
- **FR-4** The menu bar icon is a one-color template image (so macOS tints it for light, dark and
  tinted menu bars), with the Needs you count beside it only while something needs you. Idle never
  counts.
- **FR-5** The popover lists Needs you sessions, oldest first, each with project, launching app, wait
  time and the ask, with inline actions (Allow once and Deny, or the question's options; enabled by
  PRD 09) and a link that opens the window on that session.
- **FR-5a One Needs you component (V2 preparation).** The popover's Needs you list (its rows, actions,
  count and keyboard navigation) is one component that does not depend on the popover window: window
  size, focus and blur handling stay with the window. The spec's [V2 direction](../spec.md#v2-direction)
  reuses it on Home as a preview on the Needs you card (Q68). This changes no v1 behaviour.

### Notifications

- **FR-6** A native notification fires once when a session enters Needs you, naming the session and
  the ask. It does not fire again for the same attention, and never for Idle.
- **FR-7** Clicking a notification opens the window on that session's conversation.
- **FR-8** If notification permission is denied, Settings says so and links to System Settings.

### Window

- **FR-9** A sidebar with the Nakama logo, Home, Summary, Agents, Usage and Stats, the connected
  sources in its footer ("Claude Code · hooks", "OpenCode · plugin", …), and Settings at the bottom.
  It collapses to an icon rail; the choice persists. Home shows the Needs you count as a badge.
- **FR-10** ⌘K opens search over sessions (title, project, preview) and projects; choosing a result
  opens it. The search field in Home's header opens the same palette.
- **FR-11** Routes can be opened directly (from the popover, notifications and search), and the
  window restores the last screen on reopen.

### Appearance and visual language

- **FR-12** Settings › Appearance offers Light, System and Dark; System follows the Mac and says which
  it currently is. The choice persists and applies immediately.
- **FR-13** Color carries meaning only: amber means needs you, blue means working, gray means idle.
  Each status also has its own dot shape (solid, spinning ring, hollow ring), so status never relies
  on hue. Shared status pill and dot components implement this once. They also cover **Unread**
  (PRD 03, FR-18b), whose look is set by a design task (spec question Q29), and a label for the tool
  that reports a session when it is not Claude Code.
- **FR-14** Inter for interface text; JetBrains Mono for paths, commands, ids, times and numbers.
- **FR-15** Text contrast at least 4.5:1, targets at least 44 px (buttons drawn 36 px tall, with
  a 44 px hit area around them; spec question Q31), real buttons and links, visible
  focus, and full keyboard use (sidebar, filters, cards, popover, palette).
- **FR-16** Relative times ("4m", "1h") update live without re-rendering whole screens.
- **FR-17** App icon (dark default and light variant, 16 to 1024 px) and the menu bar template image,
  from the design's Icon board.

### Copy

- **FR-18** Proposed: use "your nakama" where the UI refers to your crew of agents, for example the
  Agents list heading or empty states ("None of your nakama need you"). Nakama is Japanese for
  companions and, read in Hebrew, revenge. This is a copy proposal not yet in the design (spec
  question Q17).

### Design

- **FR-19** The popover and the search palette have no design yet. A design task adds them, in dark
  and light, before they are built.

## Acceptance criteria

- **AC-1** Closing the window leaves the menu bar icon running, and the Dock icon follows FR-2 as
  decided.
- **AC-2** With start at login enabled, the app is running after logging out and in (manual check,
  recorded in the probe).
- **AC-3** The menu bar count equals the number of Needs you sessions within 1 second of a change;
  Idle sessions never change it; with zero, no number shows.
- **AC-4** Entering Needs you produces exactly one notification per attention; clicking it opens the
  session.
- **AC-5** The sidebar collapse state and the appearance choice survive a restart.
- **AC-6** ⌘K finds a session by a word in its title and opens it.
- **AC-7** An automated accessibility check (axe) reports no violations on each screen in both
  themes, and every interactive element is reachable by Tab with a visible focus ring.
- **AC-8** Status pills render a distinct shape per status (snapshot test in grayscale).

## Out of scope

- Screen contents (PRDs 05, 07, 08, 10, 14, 16).
- Reply actions themselves (PRD 09); the shell provides their places.

## Dependencies

- PRD 01 (framework, tokens), PRD 03 (session data and events).

## Untested assumptions it depends on

- **Build:** menu bar mode, login item and notifications (these can behave differently in unsigned
  development builds than in signed ones).

## Open options

- **Popover implementation:** a native menu (Tauri's tray menu: fully native, but text items only, so
  no inline question options) or a borderless webview window anchored to the tray icon (full design
  and shared components, more work on positioning and focus). The inline actions suggest the webview
  window.

## Open questions

- Q16 (color semantics), Q17 ("your nakama" copy), Q18 ("Allow once" wording), Q21 (is ⌘K global or
  in-window), Q27 (Dock icon while the window is open).
- V2, not blocking: Q68 (whether the Home preview of FR-5a opens on hover).

## Design references

Design canvas: every screen's sidebar, Settings (Appearance), Icon.
