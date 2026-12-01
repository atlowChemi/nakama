# Ignore list

Some agent sessions are not yours to watch: another agent app's own background agents, run from
its support folder, or every session one launcher starts. The ignore list (PRD 03 FR-18) keeps
them out of Nakama.

## What it does

A session is ignored when one of these matches the list:

- its project folder (`CLAUDE_PROJECT_DIR`), or the folder it started in when it reports none;
- the repository Home groups it under (the main worktree, for a session in a linked worktree);
- the app that launched it (PRD 03 FR-17), by name, as Home shows it.

An ignored session never shows on Home, in the menu bar or in a notification. **Its events are not
stored**: the backend drops them as they arrive, so Nakama keeps nothing of the session. (Spec
question Q50 records this choice.) Some cases are hidden but still stored:

- A session already stored before its folder was added stays in the database, hidden. If it was
  still open, Nakama ends it at once (reason `ignored`), and retention deletes it in time like any
  ended session. It shows again, ended, if the entry is removed first.
- A session that matches only through its repository (a linked worktree outside the ignored
  folder), or that reported its folder through a symlink, is matched once its folder resolves:
  its events are stored, and it is hidden.

Removing an entry shows the sessions it hid that are still stored, and the next events of any
session it matched. Events dropped while it was listed are gone. A session Nakama ended for the
list is ended softly: if it is still running, its next event brings it back.

## How entries match

- **Folders** are prefixes by whole path components: `~/agents` matches `~/agents` and
  `~/agents/run-1`, never `~/agents-old`.
- `~/` starts a path in your home folder. Every other entry must be absolute.
- An entry that would ignore every session (`/`, or a path that resolves to it) or every one in
  your home folder (`~`, or a folder above it such as `/Users`) is refused.
- A trailing slash, `.` and repeated slashes make no difference.
- Symlinks in an entry are resolved, so `/tmp/x` also matches `/private/tmp/x`.
- Case is ignored, as macOS volumes ignore it by default.
- **Launchers** match the launching app's name, ignoring case: `Terminal`, `VS Code`, or another
  app's bundle name.

Nothing is in the list until you add something.

## Adding a folder today

Settings will edit the list on screen (INS-7b, M5). Until then, change it from the Web Inspector of
a debug build (`pnpm tauri dev`). The change takes effect at once, with no restart.

1. Open the Nakama window, right-click anywhere and choose **Inspect Element**.
2. In the **Console** tab, run (with your folder in place of the example):

   ```js
   const { invoke } = window.__TAURI_INTERNALS__;
   const list = await invoke('get_ignore_list');
   await invoke('set_ignore_list', {
     list: {
       ...list,
       folders: [...list.folders, '~/Library/Application Support/Agent App/agent/'],
     },
   });
   ```

   It answers with the list as saved. A folder that is not absolute and does not start with `~/`
   is refused with `{ kind: "invalid", … }`, and the list stays as it was.

3. Sessions in that folder disappear from Home right away.

To ignore a launcher, add its name to `launchers` the same way. To see the list, run
`await invoke('get_ignore_list')`. To remove an entry, set the list without it.

### Without the Web Inspector

The list is saved as `ignore.json` next to the database, in
`~/Library/Application Support/dev.atlow.nakama/` (or in `NAKAMA_DATA_DIR` in a debug build that
sets it):

```json
{
  "folders": ["~/Library/Application Support/Agent App/agent/"],
  "launchers": []
}
```

Edit it while Nakama is not running; the file is read at launch. An invalid entry is logged and
left out; the others apply. A file that is not a valid list is logged and moved aside to
`ignore.json.invalid`, so your text is kept, and nothing is ignored until the list is set again. A
file that cannot be read at all is left alone: nothing is ignored, and `set_ignore_list` refuses
to overwrite it until you fix or remove it and restart Nakama.
