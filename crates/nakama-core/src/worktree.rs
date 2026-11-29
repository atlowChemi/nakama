//! Which repository a project folder belongs to, for grouping on Home (PRD 07 FR-5).
//!
//! A linked git worktree (`git worktree add ../app-feature`, or a Claude Code worktree under
//! `<repo>/.claude/worktrees/<name>`) is its own folder, but it belongs to its repository's main
//! worktree. [`linked_worktree`] tells them apart by reading a few small files, without running
//! `git`:
//!
//! 1. `<folder>/.git` is a *file* holding `gitdir: <path>`, the worktree's own git directory.
//! 2. `<path>/commondir` names the git directory it shares with the main worktree.
//! 3. That common directory is a `.git` directory, and its parent is the main worktree.
//!
//! Anything else is not a linked worktree, and the folder stands for itself: no `.git` (a plain
//! folder), a `.git` directory (a main worktree), a `.git` file whose git directory has no
//! `commondir` (a submodule, whose `.git` points into `.git/modules/`), a common directory not
//! named `.git` (a bare repository), and any file that is missing, unreadable or malformed.
//!
//! [`Worktrees`] caches the answer per folder, so each project folder is resolved once; only the
//! branch is read again, on [`Worktrees::refresh`].

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The longest a `.git`, `commondir` or `HEAD` file is read: each holds one short line.
const MAX_FILE_BYTES: u64 = 4096;

/// A folder that is a linked worktree of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWorktree {
    /// The repository's main worktree: the folder whose `.git` directory it shares.
    pub main: PathBuf,
    /// The branch checked out in it, from its `HEAD`; `None` when `HEAD` is detached or unreadable.
    pub branch: Option<String>,
    /// The worktree's own git directory, where its `HEAD` lives.
    git_dir: PathBuf,
}

/// Whether `folder` is a linked git worktree, and of which main worktree (module documentation).
/// Reads at most four small files and never runs `git`.
#[must_use]
pub fn linked_worktree(folder: &Path) -> Option<LinkedWorktree> {
    let dot_git = folder.join(".git");
    if !dot_git.metadata().ok()?.is_file() {
        return None;
    }
    let git_dir = resolve(folder, read_line(&dot_git)?.strip_prefix("gitdir:")?.trim())?;
    // A submodule's git directory has no `commondir`: it shares nothing.
    let common = resolve(&git_dir, &read_line(&git_dir.join("commondir"))?)?;
    // A bare repository's worktrees share `<repo>.git`, which has no main worktree.
    if common.file_name() != Some(OsStr::new(".git")) || !common.is_dir() {
        return None;
    }
    let main = common.parent()?.to_path_buf();
    if main == normalize(folder) {
        return None;
    }
    let branch = branch(&git_dir);
    Some(LinkedWorktree {
        main,
        branch,
        git_dir,
    })
}

/// The branch `HEAD` names in `git_dir` (`ref: refs/heads/<branch>`).
fn branch(git_dir: &Path) -> Option<String> {
    let head = read_line(&git_dir.join("HEAD"))?;
    let branch = head
        .strip_prefix("ref:")?
        .trim()
        .strip_prefix("refs/heads/")?;
    (!branch.is_empty()).then(|| branch.to_owned())
}

/// The first line of a small text file, trimmed; `None` when it is missing, unreadable, empty or
/// not UTF-8.
fn read_line(path: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// `path` as written in a file under `base`: relative paths are relative to `base`. `None` when
/// empty.
fn resolve(base: &Path, path: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }
    let path = Path::new(path);
    Some(normalize(&if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }))
}

/// Removes `.` and folds `..` without touching the disk, so paths compare as written (resolving
/// symlinks would turn `/tmp` into `/private/tmp` on macOS).
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normal.pop() {
                    normal.push(component);
                }
            }
            _ => normal.push(component),
        }
    }
    normal
}

/// [`linked_worktree`] for each project folder, resolved the first time the folder is seen and
/// cached. Shared between threads.
#[derive(Debug, Default)]
pub struct Worktrees {
    cache: Mutex<HashMap<PathBuf, Option<LinkedWorktree>>>,
}

impl Worktrees {
    /// The worktree `folder` is, resolving it if this is the first time it is seen.
    pub fn get(&self, folder: &Path) -> Option<LinkedWorktree> {
        if let Some(cached) = self.lock().get(folder) {
            return cached.clone();
        }
        self.store(folder, linked_worktree(folder))
    }

    /// Like [`Self::get`], but reads the branch again for a folder already known to be a linked
    /// worktree, since it can switch branches. Call it where blocking on a small read is fine.
    pub fn refresh(&self, folder: &Path) -> Option<LinkedWorktree> {
        let cached = self.lock().get(folder).cloned();
        match cached {
            None => self.store(folder, linked_worktree(folder)),
            Some(None) => None,
            Some(Some(mut worktree)) => {
                worktree.branch = branch(&worktree.git_dir);
                self.store(folder, Some(worktree))
            }
        }
    }

    fn store(&self, folder: &Path, worktree: Option<LinkedWorktree>) -> Option<LinkedWorktree> {
        self.lock().insert(folder.to_path_buf(), worktree.clone());
        worktree
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Option<LinkedWorktree>>> {
        // The map is consistent after any panic: every write is one insert.
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
