//! The guard script, `~/.nakama/bin/nakama-hook` (PRD 05 FR-5, spec question Q9).
//!
//! Every hook entry runs it. It `exec`s the helper, so the agent that ran the hook stays the
//! helper's direct parent (PRD 04 FR-5; INS-P1 measured both hook forms). When the app or the
//! helper is gone it exits 0 at once and prints nothing, except the neutral `{}` for
//! `PermissionRequest`, since permission hooks may fail closed on empty output (PRD 04 FR-4). So a
//! deleted app never breaks a session.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::error::InstallError;
use super::marker::{FileMarker, TargetMarker};
use super::target::{
    Action, Detection, FileChange, Finding, Purpose, Target, TargetId, TargetPlan, Workspace,
};

/// The guard script's mode: executable, as Claude Code starts it directly in exec form.
pub const GUARD_MODE: u32 = 0o755;

/// The marker entry recording that Nakama installed the guard script.
const ENTRY: &str = "guard";

/// How every guard script Nakama writes starts: its tag. A file at the guard's path that does not
/// start with it is not Nakama's, and repair leaves it alone.
const HEADER: &str = "#!/bin/sh\n# Nakama's hook guard.";

/// The guard script for `helper`.
#[must_use]
pub fn guard_script(helper: &Path) -> String {
    let helper = sh_quote(&helper.to_string_lossy());
    format!(
        "#!/bin/sh\n\
         # Nakama's hook guard. Nakama writes this file and removes it on Disconnect.\n\
         # It runs the helper in place of this shell, so the agent stays the helper's parent,\n\
         # and exits 0 quietly when the app is gone.\n\
         helper={helper}\n\
         if [ -f \"$helper\" ] && [ -x \"$helper\" ]; then\n\
         \x20 exec \"$helper\" hook \"$@\"\n\
         fi\n\
         # Permission hooks may fail closed on empty output: answer \"no decision\".\n\
         if [ \"$1\" = PermissionRequest ]; then\n\
         \x20 printf '{{}}'\n\
         fi\n\
         exit 0\n"
    )
}

/// The helper a guard script runs: the `helper=` line's word, unquoted; `None` when `script` has
/// no such line (it is not one of Nakama's).
#[must_use]
pub fn guard_helper(script: &str) -> Option<PathBuf> {
    let word = script
        .lines()
        .find_map(|line| line.strip_prefix("helper="))?;
    let mut helper = String::new();
    let mut quoted = false;
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => helper.push(chars.next()?),
            _ => helper.push(c),
        }
    }
    (!quoted).then(|| PathBuf::from(helper))
}

/// Whether the guard would run `helper`: a regular file with an execute bit, as its `[ -f ] &&
/// [ -x ]` test asks.
#[must_use]
pub fn runnable(helper: &Path) -> bool {
    std::fs::metadata(helper).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether `helper` is in a place that goes away: a mounted disk image (`/Volumes/<image>/…`) or
/// a copy macOS made by App Translocation (`…/AppTranslocation/…`). Neither Connect nor repair
/// ever points the guard there. An app installed on an external drive's own Applications folder
/// (`/Volumes/<drive>/Applications/…`) stays where it is, so it is not temporary.
#[must_use]
pub fn is_temporary_location(helper: &Path) -> bool {
    let mut parts = helper.components().map(std::path::Component::as_os_str);
    let on_volume = parts.nth(1).is_some_and(|p| p == "Volumes")
        && helper.has_root()
        && parts.nth(1).is_none_or(|p| p != "Applications");
    on_volume
        || helper
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
}

/// `s` as one single-quoted shell word.
#[must_use]
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The guard script as a target: a new file Nakama owns outright.
#[derive(Debug, Clone)]
pub struct GuardTarget {
    path: PathBuf,
    helper: PathBuf,
}

impl GuardTarget {
    pub const ID: TargetId = TargetId("nakama-hook");

    #[must_use]
    pub fn new(path: PathBuf, helper: PathBuf) -> Self {
        Self { path, helper }
    }
}

impl Target for GuardTarget {
    fn id(&self) -> TargetId {
        Self::ID
    }

    fn detect(&self) -> Detection {
        Detection { installed: true }
    }

    fn plan(
        &self,
        action: Action,
        marker: &TargetMarker,
        files: &mut Workspace,
    ) -> Result<TargetPlan, InstallError> {
        let current = files.text(&self.path)?.map(str::to_owned);
        let exists = current.is_some();
        let installed = marker.entries.contains(ENTRY);
        let unchanged = |finding: Option<Finding>| TargetPlan {
            marker: marker.clone(),
            findings: finding.into_iter().collect(),
        };
        // Repair keeps the guard as long as Nakama installed it: the hooks it serves would fail
        // without it. It never moves the hooks from one Nakama build to another on its own: only
        // when the build the guard runs is gone, and never to a place that goes away.
        let (after, new_marker) = match action {
            Action::Repair if !installed => return Ok(unchanged(None)),
            Action::Repair => {
                let other = current
                    .as_deref()
                    .and_then(guard_helper)
                    .filter(|helper| *helper != self.helper);
                if let Some(helper) = other.as_ref().filter(|helper| runnable(helper)) {
                    return Ok(unchanged(Some(Finding::OtherHelper {
                        target: Self::ID,
                        helper: helper.clone(),
                    })));
                }
                let retarget = other.is_some() || !exists;
                if retarget && is_temporary_location(&self.helper) {
                    return Ok(unchanged(Some(Finding::TemporaryLocation {
                        target: Self::ID,
                        helper: self.helper.clone(),
                    })));
                }
                let mut new_marker = TargetMarker::default();
                new_marker.entries.insert(ENTRY.to_owned());
                new_marker.files.insert(
                    self.path.clone(),
                    FileMarker {
                        created: !exists || marker.file(&self.path).created,
                        ..FileMarker::default()
                    },
                );
                (Some(guard_script(&self.helper)), new_marker)
            }
            Action::Connect => {
                // The hooks would run a helper that disappears with the disk image or the copy.
                if is_temporary_location(&self.helper) {
                    return Err(InstallError::TemporaryLocation {
                        path: self.helper.clone(),
                    });
                }
                let mut new_marker = TargetMarker::default();
                new_marker.entries.insert(ENTRY.to_owned());
                let created = !exists || marker.file(&self.path).created;
                new_marker.files.insert(
                    self.path.clone(),
                    FileMarker {
                        created,
                        ..FileMarker::default()
                    },
                );
                (Some(guard_script(&self.helper)), new_marker)
            }
            Action::Disconnect => {
                // Nakama's own file: nothing of it stays, its backup included.
                files.discard_backup(&self.path)?;
                (None, TargetMarker::default())
            }
        };
        files.write(
            &self.path,
            Self::ID,
            Purpose::GuardScript,
            after,
            GUARD_MODE,
        )?;
        Ok(TargetPlan {
            marker: new_marker,
            findings: Vec::new(),
        })
    }

    /// A repair rewrites the guard script only while it is still Nakama's (for any helper path):
    /// a script the user replaced with their own is theirs until a Connect they review.
    fn check_repair(
        &self,
        change: &FileChange,
        _old: &TargetMarker,
        _new: &TargetMarker,
    ) -> Result<(), InstallError> {
        match change.before.as_deref() {
            Some(text) if change.path == self.path && !text.starts_with(HEADER) => {
                Err(InstallError::Unexpected {
                    path: change.path.clone(),
                    reason: "it is not Nakama's guard script".to_owned(),
                })
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{guard_script, sh_quote};

    #[test]
    fn the_script_is_exactly_this() {
        let script = guard_script(Path::new("/Applications/Nakama.app/Contents/MacOS/nakama"));
        assert_eq!(
            script,
            r#"#!/bin/sh
# Nakama's hook guard. Nakama writes this file and removes it on Disconnect.
# It runs the helper in place of this shell, so the agent stays the helper's parent,
# and exits 0 quietly when the app is gone.
helper='/Applications/Nakama.app/Contents/MacOS/nakama'
if [ -f "$helper" ] && [ -x "$helper" ]; then
  exec "$helper" hook "$@"
fi
# Permission hooks may fail closed on empty output: answer "no decision".
if [ "$1" = PermissionRequest ]; then
  printf '{}'
fi
exit 0
"#
        );
    }

    #[test]
    fn temporary_locations_are_disk_images_and_translocated_copies() {
        for (path, temporary) in [
            ("/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama", true),
            ("/Volumes/Nakama 1.0/Nakama.app/Contents/MacOS/nakama", true),
            (
                "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Nakama.app/Contents/MacOS/nakama",
                true,
            ),
            (
                "/Volumes/External/Applications/Nakama.app/Contents/MacOS/nakama",
                false,
            ),
            ("/Applications/Nakama.app/Contents/MacOS/nakama", false),
            (
                "/Users/me/Applications/Nakama.app/Contents/MacOS/nakama",
                false,
            ),
            ("/Users/me/Volumes/x/nakama", false),
        ] {
            assert_eq!(
                super::is_temporary_location(Path::new(path)),
                temporary,
                "{path}"
            );
        }
    }

    #[test]
    fn every_script_starts_with_the_tag() {
        assert!(guard_script(Path::new("/x/it's/nakama")).starts_with(super::HEADER));
    }

    #[test]
    fn quoting_survives_single_quotes() {
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
    }
}
