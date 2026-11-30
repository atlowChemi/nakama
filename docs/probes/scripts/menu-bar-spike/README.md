# menu-bar-spike (SHL-P1)

Throwaway Tauri app for [SHL-P1](../../SHL-P1-menu-bar.md): tray icon and count, Dock policy, hide
on close, popover window, login item (autostart plugin and `SMAppService`) and notifications
(plugin and `UNUserNotificationCenter`). Not product code, not a workspace member.

It needs crates that pnpm's vendored set lacks, and the repository's `.cargo/config.toml` replaces
crates.io with that set. Cargo reads its configuration from the current directory, so build from a
directory outside the repository:

```bash
cd "$TMPDIR" && cargo build --manifest-path ~/Documents/repos/nakama-shl-p1/docs/probes/scripts/menu-bar-spike/Cargo.toml
```

That gives the dev build (`target/debug/menu-bar-spike`). The ad hoc signed bundle:

```bash
cd "$TMPDIR" && cargo build --release --features tauri/custom-protocol --manifest-path ~/Documents/repos/nakama-shl-p1/docs/probes/scripts/menu-bar-spike/Cargo.toml
```

```bash
cd ~/Documents/repos/nakama-shl-p1/docs/probes/scripts/menu-bar-spike && ../../../../apps/desktop/node_modules/.bin/tauri bundle --bundles app
```

Run it with a fake home and fake Nakama folders: `run.sh <out-dir> <executable> [VAR=value …]`.
`launch-type.sh <out-dir> <bundle.app> [VAR=value …]` launches through `open` and samples
`ApplicationType` for 3 s.

| Variable               | Effect                                                                                 |
| ---------------------- | -------------------------------------------------------------------------------------- |
| `SPIKE_SELFTEST=1`     | Scripted pass, logged; quits at the end (`SPIKE_SELFTEST_STAY=1` keeps it running)     |
| `SPIKE_INITIAL_POLICY` | `regular` (default), `accessory` (set before `run()`), `accessory-in-setup`            |
| `SPIKE_DOCK_MODE`      | `policy` (default, `set_activation_policy`), `dock` (`set_dock_visibility`), `none`    |
| `SPIKE_AUTOSTART_TEST` | Self test enables, lists and disables the plugin's LaunchAgent (under the fake `HOME`) |
| `SPIKE_UN_SEND`        | Self test adds a `UNNotificationRequest` (nothing shows without permission)            |
| `SPIKE_TERMINATE`      | Self test ends with `NSApp terminate:` (the ⌘Q path) instead of `app.exit(0)`          |
| `SPIKE_PREVENT_QUIT`   | `prevent_exit()` on an `ExitRequested` without a code                                  |
| `SPIKE_UN_FORCE`       | Uses `UNUserNotificationCenter` outside an `.app` bundle (aborts; shows the error)     |
| `SPIKE_SHOT_DIR`       | Where the self test saves screenshots of the tray item and popover (`run.sh` sets it)  |

`Info.plist` adds `LSUIElement`; move it away and bundle again for the variant without it. The log
also goes to `$TMPDIR/menu-bar-spike.log`, for launches with no terminal attached.
