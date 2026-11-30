//! The ignore list (PRD 03 FR-18): sessions to keep out of Nakama altogether, by project folder
//! prefix or by launcher, such as another agent app's own background agents in its support
//! folder.
//!
//! # What an ignored session is
//!
//! A session is ignored when its project folder (`CLAUDE_PROJECT_DIR`, else the folder it started
//! in), the repository folder Home groups it under, or its launcher ([`crate::launcher`]) matches
//! the list. It never appears in a session list, the menu bar or a notification: the UI bridge
//! filters every summary it sends through [`Matcher::hides`].
//!
//! Its events are **not stored** either, the more private choice: the ingest store drops an event
//! whose session matches when it arrives ([`crate::store::Intake`]), so Nakama keeps nothing of
//! it. Matching at that point is by the folder as the agent reported it and by the launcher;
//! a session that matches only through its repository's folder, or through a symlink the agent
//! reported unresolved, is stored and hidden. A session stored before its folder was added keeps
//! its stored events, hidden, until retention removes them; it shows again if the entry is
//! removed. Removing an entry never brings back events that were dropped.
//!
//! # Matching
//!
//! - Folder entries are prefixes by whole path components: `/a/b` matches `/a/b` and `/a/b/c`,
//!   never `/a/bc`. A trailing slash, `.` components and repeated slashes make no difference,
//!   and `..` is resolved by name.
//! - `~` and `~/…` expand to the home directory. Entries must be absolute after that.
//! - Each folder entry also matches through its symlinks resolved, as far as the path exists
//!   (`/tmp/x` matches `/private/tmp/x`), so a session reported under either path matches.
//! - On macOS, where volumes ignore case by default, folders match whatever their case.
//! - Launcher entries match a launcher's name ([`Launcher::name`]), ignoring case.
//!
//! # Where it lives
//!
//! The list is a JSON file next to the database, [`IGNORE_FILE`], which [`Ignore::set`] rewrites.
//! Nothing is in it until the user adds something. Changes through [`Ignore::set`] take effect at
//! once: the ingest store and the UI bridge read the current list for every event and summary.
//! A change made by editing the file takes effect at the next launch.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use serde::{Deserialize, Serialize};

use crate::launcher::Launcher;

#[cfg(test)]
mod tests;

/// The ignore list's file name, next to the database.
pub const IGNORE_FILE: &str = "ignore.json";

/// The ignore list as the user writes it, and as [`IGNORE_FILE`] holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IgnoreList {
    /// Project folder prefixes, such as `~/Library/Application Support/Agent App/agent/`.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Launcher names, such as `Agent App`.
    #[serde(default)]
    pub launchers: Vec<String>,
}

impl IgnoreList {
    /// The list with each entry trimmed, blank ones and repeats left out, in the order written.
    #[must_use]
    pub fn tidied(&self) -> Self {
        fn tidy(entries: &[String]) -> Vec<String> {
            let mut kept: Vec<String> = Vec::new();
            for entry in entries.iter().map(|entry| entry.trim()) {
                if !entry.is_empty() && !kept.iter().any(|kept| kept == entry) {
                    kept.push(entry.to_owned());
                }
            }
            kept
        }
        Self {
            folders: tidy(&self.folders),
            launchers: tidy(&self.launchers),
        }
    }
}

/// Why an ignore list was not saved.
#[derive(Debug)]
pub enum IgnoreError {
    /// A folder entry is not absolute, and does not start with `~`.
    NotAbsolute(String),
    /// A folder entry starts with `~`, and the home directory is unknown.
    NoHome(String),
    /// The file could not be written. The list in effect did not change.
    Io(std::io::Error),
}

impl std::fmt::Display for IgnoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAbsolute(entry) => {
                write!(
                    f,
                    "{entry:?} is not an absolute folder (start it with / or ~/)"
                )
            }
            Self::NoHome(entry) => {
                write!(f, "{entry:?} needs the home directory, which is unknown")
            }
            Self::Io(error) => write!(f, "the ignore list could not be saved: {error}"),
        }
    }
}

impl std::error::Error for IgnoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::NotAbsolute(_) | Self::NoHome(_) => None,
        }
    }
}

/// An ignore list, ready to match (module docs, "Matching").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Matcher {
    /// Each folder entry's components, as written and with its symlinks resolved.
    folders: Vec<Vec<String>>,
    /// Launcher names, lowercased.
    launchers: Vec<String>,
    /// Whether folders match whatever their case.
    ignore_case: bool,
}

impl Matcher {
    /// Matches `list`, with `~` meaning `home`, resolving each folder's symlinks on the disk, and
    /// ignoring case on macOS. Reads the disk: call it off the main thread.
    ///
    /// # Errors
    ///
    /// When a folder entry is not absolute, or needs an unknown home directory.
    pub fn new(list: &IgnoreList, home: Option<&Path>) -> Result<Self, IgnoreError> {
        Self::with(list, home, cfg!(target_os = "macos"), resolve_symlinks)
    }

    /// [`Self::new`], with symlinks resolved through `resolve` and the case rule given.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn with(
        list: &IgnoreList,
        home: Option<&Path>,
        ignore_case: bool,
        resolve: impl Fn(&Path) -> Option<PathBuf>,
    ) -> Result<Self, IgnoreError> {
        let list = list.tidied();
        let mut matcher = Self {
            folders: Vec::new(),
            launchers: list
                .launchers
                .iter()
                .map(|name| name.to_lowercase())
                .collect(),
            ignore_case,
        };
        for entry in &list.folders {
            let path = expand(entry, home)?;
            let written = matcher.components(&path);
            let resolved = resolve(&path).map(|path| matcher.components(&path));
            for components in std::iter::once(written).chain(resolved) {
                if !matcher.folders.contains(&components) {
                    matcher.folders.push(components);
                }
            }
        }
        Ok(matcher)
    }

    /// Whether the list is empty: nothing is ever hidden.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.launchers.is_empty()
    }

    /// Whether a session with these folders (its project folder, the folder it started in, the
    /// repository Home groups it under) or this launcher is ignored. Blank folders and relative
    /// ones never match. Reads nothing from the disk.
    pub fn hides<'a>(
        &self,
        folders: impl IntoIterator<Item = &'a str>,
        launcher: Option<&Launcher>,
    ) -> bool {
        if self.is_empty() {
            return false;
        }
        launcher.is_some_and(|launcher| self.hides_launcher(launcher))
            || folders.into_iter().any(|folder| self.hides_folder(folder))
    }

    /// Whether `folder` is, or is inside, an ignored folder.
    #[must_use]
    pub fn hides_folder(&self, folder: &str) -> bool {
        let path = Path::new(folder);
        if self.folders.is_empty() || !path.is_absolute() {
            return false;
        }
        let components = self.components(path);
        self.folders
            .iter()
            .any(|prefix| components.starts_with(prefix))
    }

    /// Whether `launcher` is ignored by name.
    #[must_use]
    pub fn hides_launcher(&self, launcher: &Launcher) -> bool {
        let name = launcher.name.to_lowercase();
        self.launchers.contains(&name)
    }

    /// `path`'s normal components, `..` resolved by name, in the case they compare in.
    fn components(&self, path: &Path) -> Vec<String> {
        let mut components: Vec<String> = Vec::new();
        for component in path.components() {
            match component {
                Component::Normal(name) => {
                    let name = name.to_string_lossy();
                    components.push(if self.ignore_case {
                        name.to_lowercase()
                    } else {
                        name.into_owned()
                    });
                }
                Component::ParentDir => {
                    components.pop();
                }
                Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
            }
        }
        components
    }
}

/// `entry` with a leading `~` expanded to `home`; it must be absolute then.
fn expand(entry: &str, home: Option<&Path>) -> Result<PathBuf, IgnoreError> {
    let path = if entry == "~" || entry.starts_with("~/") {
        let home = home.ok_or_else(|| IgnoreError::NoHome(entry.to_owned()))?;
        home.join(entry.trim_start_matches('~').trim_start_matches('/'))
    } else {
        PathBuf::from(entry)
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(IgnoreError::NotAbsolute(entry.to_owned()))
    }
}

/// `path` with its symlinks resolved, as far as it exists: the deepest existing folder is
/// resolved and the rest appended. `None` when nothing of it can be resolved.
fn resolve_symlinks(path: &Path) -> Option<PathBuf> {
    let mut missing: Vec<&std::ffi::OsStr> = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(resolved) = existing.canonicalize() {
            return Some(
                missing
                    .iter()
                    .rev()
                    .fold(resolved, |path, name| path.join(name)),
            );
        }
        missing.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

/// The ignore list in effect, shared by the ingest store, the UI bridge and the commands that
/// read and change it. Changes take effect at once (module docs).
#[derive(Debug)]
pub struct Ignore {
    /// Where the list is saved; `None` keeps it in memory only.
    path: Option<PathBuf>,
    home: Option<PathBuf>,
    current: RwLock<(IgnoreList, Arc<Matcher>)>,
}

impl Default for Ignore {
    fn default() -> Self {
        Self::in_memory(None)
    }
}

impl Ignore {
    /// An empty list kept in memory only, with `~` meaning `home`. For tests, and for when the
    /// support directory is unknown.
    #[must_use]
    pub fn in_memory(home: Option<PathBuf>) -> Self {
        Self {
            path: None,
            home,
            current: RwLock::default(),
        }
    }

    /// The list saved at `path`, with `~` meaning `home`. A missing file is an empty list; one
    /// that cannot be read or matched is logged and read as empty (it is replaced on the next
    /// [`Self::set`]). Reads the disk.
    #[must_use]
    pub fn load(path: PathBuf, home: Option<PathBuf>) -> Self {
        let ignore = Self {
            path: Some(path),
            home,
            current: RwLock::default(),
        };
        let Some(path) = &ignore.path else {
            return ignore;
        };
        let list = match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<IgnoreList>(&bytes) {
                Ok(list) => list,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "the ignore list is not valid JSON: nothing is ignored");
                    return ignore;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return ignore,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "the ignore list could not be read: nothing is ignored");
                return ignore;
            }
        };
        match Matcher::new(&list, ignore.home.as_deref()) {
            Ok(matcher) => *ignore.write() = (list.tidied(), Arc::new(matcher)),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "the ignore list has an invalid entry: nothing is ignored");
            }
        }
        ignore
    }

    /// The list in effect.
    #[must_use]
    pub fn list(&self) -> IgnoreList {
        self.read().0.clone()
    }

    /// The list in effect, ready to match.
    #[must_use]
    pub fn matcher(&self) -> Arc<Matcher> {
        Arc::clone(&self.read().1)
    }

    /// Replaces the list, saves it and puts it in effect at once. Returns the list as saved
    /// ([`IgnoreList::tidied`]). Reads and writes the disk: call it off the main thread.
    ///
    /// # Errors
    ///
    /// When an entry is invalid or the file cannot be written; the list in effect is unchanged.
    pub fn set(&self, list: &IgnoreList) -> Result<IgnoreList, IgnoreError> {
        let list = list.tidied();
        let matcher = Matcher::new(&list, self.home.as_deref())?;
        if let Some(path) = &self.path {
            save(path, &list).map_err(IgnoreError::Io)?;
        }
        *self.write() = (list.clone(), Arc::new(matcher));
        Ok(list)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, (IgnoreList, Arc<Matcher>)> {
        // Each write replaces the whole value, so it is consistent after any panic.
        self.current.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, (IgnoreList, Arc<Matcher>)> {
        self.current.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Writes `list` to `path` through a temporary file and a rename, so a crash never leaves half a
/// file, with mode 0600.
fn save(path: &Path, list: &IgnoreList) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut json = serde_json::to_vec_pretty(list).map_err(std::io::Error::other)?;
    json.push(b'\n');
    let temporary = path.with_extension("json.tmp");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&json)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}
