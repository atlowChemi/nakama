//! The guard script, `~/.nakama/bin/nakama-hook` (PRD 05 FR-5, spec question Q9).
//!
//! Every hook entry runs it. It `exec`s the helper, so the agent that ran the hook stays the
//! helper's direct parent (PRD 04 FR-5; INS-P1 measured both hook forms). When the app or the
//! helper is gone it exits 0 at once and prints nothing, except the neutral `{}` for
//! `PermissionRequest`, since permission hooks may fail closed on empty output (PRD 04 FR-4). So a
//! deleted app never breaks a session.

use std::path::{Path, PathBuf};

use super::error::InstallError;
use super::files;
use super::marker::{FileMarker, TargetMarker};
use super::target::{Action, Detection, FileChange, Purpose, Target, TargetId, TargetPlan};

/// The guard script's mode: executable, as Claude Code starts it directly in exec form.
pub const GUARD_MODE: u32 = 0o755;

/// The marker entry recording that Nakama installed the guard script.
const ENTRY: &str = "guard";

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
         if [ -x \"$helper\" ]; then\n\
         \x20 exec \"$helper\" hook \"$@\"\n\
         fi\n\
         # Permission hooks may fail closed on empty output: answer \"no decision\".\n\
         if [ \"$1\" = PermissionRequest ]; then\n\
         \x20 printf '{{}}'\n\
         fi\n\
         exit 0\n"
    )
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

    fn plan(&self, action: Action, marker: &TargetMarker) -> Result<TargetPlan, InstallError> {
        let snapshot = files::read(&self.path)?;
        let before = match &snapshot.bytes {
            Some(bytes) => {
                Some(
                    String::from_utf8(bytes.clone()).map_err(|_| InstallError::NotUtf8 {
                        path: self.path.clone(),
                    })?,
                )
            }
            None => None,
        };
        let installed = marker.entries.contains(ENTRY);
        // Repair keeps the guard as long as Nakama installed it: the hooks it serves would fail
        // without it.
        let (after, new_marker) = match action {
            Action::Repair if !installed => {
                return Ok(TargetPlan {
                    changes: Vec::new(),
                    marker: marker.clone(),
                    findings: Vec::new(),
                });
            }
            Action::Connect | Action::Repair => {
                let mut new_marker = TargetMarker::default();
                new_marker.entries.insert(ENTRY.to_owned());
                let created = before.is_none() || marker.file(&self.path).created;
                new_marker.files.insert(
                    self.path.clone(),
                    FileMarker {
                        created,
                        ..FileMarker::default()
                    },
                );
                (Some(guard_script(&self.helper)), new_marker)
            }
            Action::Disconnect => (None, TargetMarker::default()),
        };
        let changes = FileChange::new(
            Self::ID,
            self.path.clone(),
            Purpose::GuardScript,
            snapshot,
            before,
            after,
            GUARD_MODE,
        );
        Ok(TargetPlan {
            changes: changes.into_iter().collect(),
            marker: new_marker,
            findings: Vec::new(),
        })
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
if [ -x "$helper" ]; then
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
    fn quoting_survives_single_quotes() {
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
    }
}
