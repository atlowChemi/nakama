//! Reading and writing the files Nakama edits: symbolic links followed safely, a single sibling
//! backup before every write (PRD 05 FR-3), and atomic writes that keep the file's mode (FR-8).
//!
//! - **Symbolic links.** A config file that is a link (a dotfiles repository, say) is read and
//!   written through it: the new file is renamed over the link's target, so the link stays a link.
//!   A link to something that is not a regular file, or to nothing, is refused. Files are opened
//!   with `O_NOFOLLOW` once resolved.
//! - **Backup.** Before a file is replaced or removed, its bytes go to `<file>.nakama-backup` next
//!   to the path as configured, with the file's mode (`0600` stays `0600`, spec question Q36). Each
//!   write replaces the previous backup.
//! - **Atomic write.** The new bytes go to `.<file>.nakama-tmp` in the same directory, are synced,
//!   and then renamed over the file, so a crash leaves the old file or the new one, never part of
//!   one (AC-7). A temporary file left by a crash is replaced by the next write.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::error::InstallError;

/// Mode for directories the installer creates (`~/.nakama/bin`, the markers directory, a missing
/// `~/.claude`): only the user may enter them.
const DIR_MODE: u32 = 0o700;

/// What a file held when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// The path to write: the configured path, or a symbolic link's target.
    pub resolved: PathBuf,
    /// The file's bytes; `None` if there is no file.
    pub bytes: Option<Vec<u8>>,
    /// The file's permission bits; 0 if there is no file.
    pub mode: u32,
}

/// `<file>.nakama-backup`, next to `path` as configured.
#[must_use]
pub fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".nakama-backup", "")
}

fn temp_path(path: &Path) -> PathBuf {
    with_suffix(path, ".nakama-tmp", ".")
}

fn with_suffix(path: &Path, suffix: &str, prefix: &str) -> PathBuf {
    let mut name = OsString::from(prefix);
    name.push(path.file_name().unwrap_or_default());
    name.push(suffix);
    path.with_file_name(name)
}

/// `O_NOFOLLOW`, as `OpenOptionsExt::custom_flags` takes it.
fn no_follow() -> i32 {
    i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).expect("O_NOFOLLOW fits in an i32")
}

/// The path to read and write for `path`: itself, or a symbolic link's final target.
fn resolve(path: &Path) -> Result<PathBuf, InstallError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(path.to_owned()),
        Err(error) => Err(InstallError::io(path)(error)),
        Ok(metadata) if metadata.file_type().is_symlink() => match fs::canonicalize(path) {
            Ok(target) => Ok(target),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Err(InstallError::DanglingSymlink {
                    path: path.to_owned(),
                })
            }
            Err(error) => Err(InstallError::io(path)(error)),
        },
        Ok(_) => Ok(path.to_owned()),
    }
}

/// Reads `path`, following a symbolic link. A missing file is a snapshot without bytes.
pub(crate) fn read(path: &Path) -> Result<Snapshot, InstallError> {
    let resolved = resolve(path)?;
    let metadata = match fs::symlink_metadata(&resolved) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Snapshot {
                resolved,
                bytes: None,
                mode: 0,
            });
        }
        Err(error) => return Err(InstallError::io(path)(error)),
        Ok(metadata) => metadata,
    };
    if !metadata.is_file() {
        return Err(InstallError::NotAFile {
            path: path.to_owned(),
        });
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(no_follow())
        .open(&resolved)
        .map_err(InstallError::io(path))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(InstallError::io(path))?;
    Ok(Snapshot {
        resolved,
        bytes: Some(bytes),
        mode: metadata.permissions().mode() & 0o7777,
    })
}

/// Called with the temporary file's path once it is written and synced, just before the rename
/// (or with the file's path just before a removal). Tests inject a failure or a crash here.
pub(crate) type BeforeCommit<'a> = &'a mut dyn FnMut(&Path) -> io::Result<()>;

/// Replaces the file `before` was read from with `after` (bytes and mode), or removes it for
/// `None`. If there was a file, it is copied to [`backup_path`] first; with `backup` false (a file
/// of Nakama's own being removed) the backup is removed instead.
pub(crate) fn commit(
    path: &Path,
    before: &Snapshot,
    after: Option<(&[u8], u32)>,
    backup: bool,
    hook: BeforeCommit<'_>,
) -> Result<(), InstallError> {
    let backup_file = backup_path(path);
    match &before.bytes {
        Some(bytes) if backup => write_atomic(&backup_file, bytes, before.mode, &mut |_| Ok(()))
            .map_err(InstallError::io(&backup_file))?,
        _ if !backup => remove_if_present(&backup_file)?,
        _ => {}
    }
    let target = &before.resolved;
    // Right before the rename or removal, the file must still be as the plan read it: another
    // program (Claude Code migrating its settings as it starts, Q38) may have written it since the
    // caller compared, during the backup and the syncs. Then nothing replaces its write.
    let changed = std::cell::Cell::new(false);
    let mut last_check = |temp: &Path| -> io::Result<()> {
        hook(temp)?;
        if read(path).ok().as_ref() != Some(before) {
            changed.set(true);
            return Err(io::Error::other("changed since the plan"));
        }
        Ok(())
    };
    let error = |error: io::Error| {
        if changed.get() {
            InstallError::Changed {
                path: path.to_owned(),
            }
        } else {
            InstallError::io(path)(error)
        }
    };
    let Some((bytes, mode)) = after else {
        last_check(target).map_err(error)?;
        return remove_if_present(target);
    };
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_dir(dir).map_err(InstallError::io(dir))?;
    }
    write_atomic(target, bytes, mode, &mut last_check).map_err(error)
}

fn remove_if_present(path: &Path) -> Result<(), InstallError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(InstallError::io(path)(error)),
        _ => Ok(()),
    }
}

/// Puts the backup of `path` back (PRD 05 FR-3, AC-3): the file then holds exactly the backup's
/// bytes, with its mode. The backup itself stays.
///
/// # Errors
///
/// [`InstallError`] if there is no backup or it cannot be read or written.
pub fn restore_backup(path: &Path) -> Result<(), InstallError> {
    let backup_file = backup_path(path);
    let backup = read(&backup_file)?;
    let Some(bytes) = backup.bytes else {
        return Err(InstallError::io(&backup_file)(ErrorKind::NotFound.into()));
    };
    let target = read(path)?.resolved;
    write_atomic(&target, &bytes, backup.mode, &mut |_| Ok(())).map_err(InstallError::io(path))
}

/// Writes `bytes` to a temporary file next to `path`, syncs it, calls `hook`, and renames it over
/// `path`. On any failure before the rename the temporary file is removed and `path` is untouched.
pub(crate) fn write_atomic(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    hook: BeforeCommit<'_>,
) -> io::Result<()> {
    let temp = temp_path(path);
    // A temporary file left by a crash; never followed if it is a link.
    match fs::remove_file(&temp) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(no_follow())
            .open(&temp)?;
        file.write_all(bytes)?;
        // The umask may have cleared bits of `mode`.
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
        drop(file);
        hook(&temp)?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return result;
    }
    // Make the rename itself durable; a failure here leaves the new file in place.
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = File::open(dir).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

/// Creates `dir` and missing parents with mode 0700. An existing directory is left as it is.
pub(crate) fn create_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(DIR_MODE).create(dir)
}
