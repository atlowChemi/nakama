//! The socket file: its private directory, the single-instance lock, stale-socket cleanup and
//! binding.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use super::IngestError;

/// The socket's directory, relative to the home directory (spec question Q6). It also holds the
/// guard script other tools call, so it stays short and outside Application Support.
pub const SOCKET_DIR: &str = ".nakama";

/// The socket's file name inside [`SOCKET_DIR`].
pub const SOCKET_FILE: &str = "nakama.sock";

/// Mode of the socket's directory: only the user may enter it.
const DIR_MODE: u32 = 0o700;

/// Mode of the socket and the lock file: only the user may use them.
const FILE_MODE: u32 = 0o600;

/// `~/.nakama/nakama.sock`. `None` when the home directory is unknown.
#[must_use]
pub fn default_socket_path() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(SOCKET_DIR).join(SOCKET_FILE))
}

/// The single-instance lock file for `socket_path`: the socket's file name with `.lock` added,
/// next to it (`~/.nakama/nakama.sock.lock`).
#[must_use]
pub fn lock_path(socket_path: &Path) -> PathBuf {
    let mut name = socket_path
        .file_name()
        .map_or_else(OsString::new, ToOwned::to_owned);
    name.push(".lock");
    socket_path.with_file_name(name)
}

/// The user this process runs as: the only owner the socket's directory, lock file and socket
/// may have.
fn effective_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// Creates the socket's directory (mode 0700) and takes the single-instance lock.
///
/// The directory and the lock file must belong to the user Nakama runs as
/// ([`IngestError::NotOwned`]), and the lock file must not be a symbolic link (it is opened with
/// `O_NOFOLLOW`).
///
/// The lock is an exclusive `flock` on [`lock_path`], held for as long as the returned file is
/// open. The kernel drops it when the process exits, so a crash never leaves it behind. The lock
/// file itself is never removed: removing it could let two instances lock two different files.
pub(super) fn lock(socket_path: &Path) -> Result<File, IngestError> {
    lock_as(socket_path, effective_uid())
}

/// [`lock`], with `uid` as the required owner.
fn lock_as(socket_path: &Path, uid: u32) -> Result<File, IngestError> {
    if let Some(dir) = socket_path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        create_private_dir(dir, uid)?;
    }
    let path = lock_path(socket_path);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(FILE_MODE)
        .custom_flags(no_follow())
        .open(&path)
        .map_err(IngestError::io("opening the lock file", &path))?;
    let metadata = file
        .metadata()
        .map_err(IngestError::io("inspecting the lock file", &path))?;
    check_owner(&path, metadata.uid(), uid)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(IngestError::AlreadyRunning {
            socket_path: socket_path.to_owned(),
        }),
        Err(TryLockError::Error(error)) => {
            Err(IngestError::io("locking the lock file", &path)(error))
        }
    }
}

/// `O_NOFOLLOW`, as `OpenOptionsExt::custom_flags` takes it.
fn no_follow() -> i32 {
    i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).expect("O_NOFOLLOW fits in an i32")
}

/// Fails with [`IngestError::NotOwned`] unless `owner` is `uid`.
fn check_owner(path: &Path, owner: u32, uid: u32) -> Result<(), IngestError> {
    if owner == uid {
        Ok(())
    } else {
        Err(IngestError::NotOwned {
            path: path.to_owned(),
            owner,
        })
    }
}

/// Creates `dir` and any missing parents with mode 0700, checks that `dir` belongs to `uid`, and
/// sets an existing `dir` to 0700.
fn create_private_dir(dir: &Path, uid: u32) -> Result<(), IngestError> {
    let failed = || IngestError::io("creating the directory", dir);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(dir)
        .map_err(failed())?;
    let metadata = fs::metadata(dir).map_err(failed())?;
    check_owner(dir, metadata.uid(), uid)?;
    if metadata.permissions().mode() & 0o777 != DIR_MODE {
        fs::set_permissions(dir, Permissions::from_mode(DIR_MODE)).map_err(failed())?;
    }
    Ok(())
}

/// Removes a stale socket file left at `path` by a run that crashed. Called with the lock held.
///
/// A socket that belongs to another user is never Nakama's: it is removed without being
/// connected to (the directory is the user's own, so removing it works). A socket of the user's
/// own that accepts a connection belongs to a live server that does not hold the lock (it should
/// not exist, but it is not stolen): that counts as [`IngestError::AlreadyRunning`]. A path that
/// is not a socket is never removed.
pub(super) fn clear_stale(path: &Path) -> Result<(), IngestError> {
    clear_stale_as(path, effective_uid())
}

/// [`clear_stale`], with `uid` as the user whose sockets may be Nakama's.
fn clear_stale_as(path: &Path, uid: u32) -> Result<(), IngestError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(IngestError::io("inspecting the socket", path)(error)),
    };
    if !metadata.file_type().is_socket() {
        return Err(IngestError::SocketPathOccupied {
            path: path.to_owned(),
        });
    }
    if metadata.uid() != uid {
        tracing::warn!(
            socket = %path.display(),
            owner = metadata.uid(),
            "removing a socket that belongs to another user"
        );
        return remove(path).map_err(|_| IngestError::NotOwned {
            path: path.to_owned(),
            owner: metadata.uid(),
        });
    }
    match UnixStream::connect(path) {
        Ok(_) => Err(IngestError::AlreadyRunning {
            socket_path: path.to_owned(),
        }),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            tracing::info!(socket = %path.display(), "removing a stale socket");
            remove(path).map_err(IngestError::io("removing the stale socket", path))
        }
        Err(error) => Err(IngestError::io("probing the socket", path)(error)),
    }
}

/// Removes `path`; already gone counts as removed.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Binds the socket at `path`, sets it to mode 0600 and makes it non-blocking. The returned guard
/// owns `lock` and removes the socket file when dropped.
pub(super) fn bind(path: &Path, lock: File) -> Result<(UnixListener, SocketGuard), IngestError> {
    let listener = UnixListener::bind(path).map_err(IngestError::io("binding the socket", path))?;
    let mut guard = SocketGuard {
        path: path.to_owned(),
        identity: None,
        _lock: lock,
    };
    let metadata =
        fs::symlink_metadata(path).map_err(IngestError::io("inspecting the socket", path))?;
    guard.identity = Some((metadata.dev(), metadata.ino()));
    fs::set_permissions(path, Permissions::from_mode(FILE_MODE))
        .map_err(IngestError::io("setting the mode of the socket", path))?;
    listener
        .set_nonblocking(true)
        .map_err(IngestError::io("configuring the socket", path))?;
    Ok((listener, guard))
}

/// Removes the socket file this server bound, then releases the single-instance lock.
#[derive(Debug)]
pub(super) struct SocketGuard {
    path: PathBuf,
    /// Device and inode of the socket file this server created, until it is removed.
    identity: Option<(u64, u64)>,
    /// Dropped after [`Drop::drop`] has removed the socket file.
    _lock: File,
}

impl SocketGuard {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the socket file, if it is still the one this server created.
    pub(super) fn unlink(&mut self) {
        let Some((dev, ino)) = self.identity.take() else {
            return;
        };
        let ours = fs::symlink_metadata(&self.path)
            .is_ok_and(|metadata| metadata.dev() == dev && metadata.ino() == ino);
        if ours && let Err(error) = fs::remove_file(&self.path) {
            tracing::warn!(%error, socket = %self.path.display(), "removing the socket failed");
        }
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        self.unlink();
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    /// A user id that is not the test's own.
    fn someone_else() -> u32 {
        effective_uid().wrapping_add(1)
    }

    #[test]
    fn a_directory_of_another_user_is_refused() {
        let dir = TempDir::new().unwrap();
        let socket = dir.path().join(".nakama/nakama.sock");
        let result = lock_as(&socket, someone_else());
        assert!(
            matches!(&result, Err(IngestError::NotOwned { path, owner })
                if path == socket.parent().unwrap() && *owner == effective_uid()),
            "{result:?}"
        );
        // The user's own directory is accepted.
        assert!(lock_as(&socket, effective_uid()).is_ok());
    }

    #[test]
    fn a_lock_file_that_is_a_symbolic_link_is_refused() {
        let dir = TempDir::new().unwrap();
        let socket = dir.path().join("nakama.sock");
        let target = dir.path().join("elsewhere");
        fs::write(&target, "").unwrap();
        symlink(&target, lock_path(&socket)).unwrap();
        let result = lock(&socket);
        assert!(
            matches!(
                &result,
                Err(IngestError::Io {
                    action: "opening the lock file",
                    ..
                })
            ),
            "{result:?}"
        );
    }

    #[test]
    fn a_socket_of_another_user_is_removed_without_being_trusted() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nakama.sock");
        // Live and answering: as the user's own it would count as a running Nakama.
        let _live = UnixListener::bind(&path).unwrap();
        assert!(matches!(
            clear_stale_as(&path, effective_uid()),
            Err(IngestError::AlreadyRunning { .. })
        ));
        clear_stale_as(&path, someone_else()).unwrap();
        assert!(!path.exists());
    }
}
