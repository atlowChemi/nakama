# Managed settings fixtures (INS-5)

Generic shapes of Claude Code's managed settings, for `installer/tests/managed.rs`. Each test copies
them into a temporary home at the paths `Paths::for_home` gives the system locations, so no test
reads the real `/Library/Application Support/ClaudeCode` or `/Library/Managed Preferences`.

| File                            | Blocks Nakama's hooks                                                          |
| ------------------------------- | ------------------------------------------------------------------------------ |
| `managed-hooks-only.json`       | Yes: `allowManagedHooksOnly` (with a managed hook of its own)                  |
| `managed-hooks-only.plist`      | Yes: the same key, as the `com.anthropic.claudecode` preferences plist         |
| `disable-all-hooks.json`        | Yes: `disableAllHooks` (also in the user's `settings.json`)                    |
| `disable-all-hooks-quoted.json` | No: Claude Code drops a quoted Boolean                                         |
| `allows-hooks.json`             | No: a managed `disableAllHooks: false`, which outranks the user's `true`       |
| `unrelated-policy.json`         | No: a policy that does not touch hooks                                         |
| `merge-sources.json`            | No by itself: `managedSourcesBehavior: "merge"`, so lower sources' locks apply |
