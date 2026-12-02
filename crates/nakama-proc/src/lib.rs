//! The macOS process table: every process ID ([`pids`]), then one process at a time: a process's
//! name, parent and owner ([`short_info`]), the same with its start time ([`info`]), and its
//! executable path ([`path`]).
//!
//! Read with `libproc`, part of libSystem, which every macOS program links: no extra crate, no
//! filesystem, and never `ps`, so each read is one system call of a few microseconds and safe to
//! make on the hook path. This crate is Nakama's one binding to it, and so its one `unsafe`
//! surface: the hook helper names an unrecognized agent with it (PRD 04 FR-13), and the backend
//! walks a session's ancestry with it to find its launcher (PRD 03 FR-17).
//!
//! **Root-owned processes.** The kernel refuses [`info`] (`PROC_PIDTBSDINFO`) for a process owned
//! by another user, root included, such as `/usr/bin/login`, which terminal apps start the shell
//! with, or `launchd`. [`short_info`] (`PROC_PIDT_SHORTBSDINFO`) and [`path`] still answer for
//! them, so a walk up a process's ancestry reads [`short_info`], and only a process of the same
//! user, such as the agent itself, is read with [`info`] for its start time.
//!
//! Nakama runs on macOS. Elsewhere every read is `None`.

/// A process's name and parent: what [`short_info`] reads, for any process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortInfo {
    /// The process name the kernel keeps: up to 16 bytes of the executable's name as it was
    /// started (`p_comm`).
    pub name: String,
    /// The parent's PID.
    pub parent: u32,
    /// The user ID the process runs as (its effective user).
    pub uid: u32,
}

/// One process, as the process table describes it to its own user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    /// The process name the kernel keeps: up to 32 bytes of the executable's name as it was
    /// started (`p_name`), else up to 16 (`p_comm`).
    pub name: String,
    /// The parent's PID.
    pub parent: u32,
    /// When the process started, in microseconds since the Unix epoch.
    pub started_micros: u64,
    /// Whether the process has a controlling terminal: one started from a shell in a terminal
    /// does; one an app or `launchd` started does not.
    pub terminal: bool,
    /// Whether the process leads its own process group (its group ID is its PID). A shell with
    /// job control, such as one at a terminal's prompt, starts each command line as a group of
    /// its own, led by its first process. A script's commands, and the commands of `sh -c` with
    /// more than one, join the script's or `sh`'s group instead.
    pub group_leader: bool,
}

/// The name and parent of process `pid`, whoever owns it: `None` if it does not exist, cannot be
/// read, or has no UTF-8 name.
#[must_use]
pub fn short_info(pid: u32) -> Option<ShortInfo> {
    sys::short_info(pid)
}

/// The process `pid`, with its start time: `None` if it does not exist, cannot be read (it belongs
/// to another user, root included), or has no UTF-8 name. Use [`short_info`] when the start time
/// is not needed.
#[must_use]
pub fn info(pid: u32) -> Option<ProcessInfo> {
    sys::info(pid)
}

/// The executable path of process `pid`: `None` if it cannot be read or is not UTF-8.
#[must_use]
pub fn path(pid: u32) -> Option<String> {
    sys::path(pid)
}

/// Every process ID in the table, in no particular order; empty if it cannot be read. A process
/// may exit between this and a read of it, which then answers `None`.
#[must_use]
pub fn pids() -> Vec<u32> {
    sys::pids()
}

#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::c_void;

    use super::{ProcessInfo, ShortInfo};

    /// `PROC_PIDTBSDINFO`: a process's `proc_bsdinfo`.
    const PROC_PIDTBSDINFO: i32 = 3;
    /// `PROC_PIDT_SHORTBSDINFO`: a process's `proc_bsdshortinfo`.
    const PROC_PIDT_SHORTBSDINFO: i32 = 13;
    /// `NODEV`, `(dev_t)-1`: the terminal device of a process with no controlling terminal.
    const NODEV: u32 = u32::MAX;
    /// `PROC_PIDPATHINFO_MAXSIZE`: room for the longest executable path.
    const PATH_MAX_SIZE: usize = 4 * 1024;

    /// `struct proc_bsdinfo` from `<sys/proc_info.h>`, 136 bytes.
    #[repr(C)]
    #[derive(Default)]
    struct BsdInfo {
        flags: u32,
        status: u32,
        xstatus: u32,
        pid: u32,
        ppid: u32,
        uid: u32,
        gid: u32,
        ruid: u32,
        rgid: u32,
        svuid: u32,
        svgid: u32,
        reserved: u32,
        comm: [u8; 16],
        name: [u8; 32],
        nfiles: u32,
        pgid: u32,
        pjobc: u32,
        tdev: u32,
        tpgid: u32,
        nice: i32,
        start_sec: u64,
        start_usec: u64,
    }

    const _: () = assert!(size_of::<BsdInfo>() == 136);

    /// `struct proc_bsdshortinfo` from `<sys/proc_info.h>`, 64 bytes.
    #[repr(C)]
    #[derive(Default)]
    struct BsdShortInfo {
        pid: u32,
        ppid: u32,
        pgid: u32,
        status: u32,
        comm: [u8; 16],
        flags: u32,
        uid: u32,
        gid: u32,
        ruid: u32,
        rgid: u32,
        svuid: u32,
        svgid: u32,
        rfu: u32,
    }

    const _: () = assert!(size_of::<BsdShortInfo>() == 64);

    #[expect(
        unsafe_code,
        reason = "libSystem's libproc: the process table with no extra crate and no `ps`"
    )]
    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
        fn proc_listallpids(buffer: *mut c_void, size: i32) -> i32;
    }

    /// Room for processes started between counting and listing them.
    const PID_SLACK: usize = 64;

    pub fn short_info(pid: u32) -> Option<ShortInfo> {
        let mut info = BsdShortInfo::default();
        read(pid, PROC_PIDT_SHORTBSDINFO, &mut info)?;
        Some(ShortInfo {
            name: text(&info.comm)?,
            parent: info.ppid,
            uid: info.uid,
        })
    }

    pub fn info(pid: u32) -> Option<ProcessInfo> {
        let mut info = BsdInfo::default();
        read(pid, PROC_PIDTBSDINFO, &mut info)?;
        let name = text(&info.name).or_else(|| text(&info.comm))?;
        Some(ProcessInfo {
            name,
            parent: info.ppid,
            started_micros: info
                .start_sec
                .saturating_mul(1_000_000)
                .saturating_add(info.start_usec),
            terminal: info.tdev != NODEV,
            group_leader: info.pgid == info.pid,
        })
    }

    pub fn path(pid: u32) -> Option<String> {
        let pid = i32::try_from(pid).ok()?;
        let mut buffer = vec![0_u8; PATH_MAX_SIZE];
        let size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `buffer` is a live, writable allocation of `size` bytes, and `proc_pidpath`
        // writes at most `size` bytes into it. It returns the path's length, or 0 or less.
        #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
        let written = unsafe { proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), size) };
        let written = usize::try_from(written).ok().filter(|&len| len > 0)?;
        buffer.truncate(written);
        String::from_utf8(buffer).ok()
    }

    pub fn pids() -> Vec<u32> {
        // SAFETY: a null buffer of size 0 asks only for the number of processes.
        #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
        let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
        let Ok(count) = usize::try_from(count) else {
            return Vec::new();
        };
        let mut buffer = vec![0_i32; count + PID_SLACK];
        let Ok(size) = i32::try_from(buffer.len() * size_of::<i32>()) else {
            return Vec::new();
        };
        // SAFETY: `buffer` is a live, writable allocation of `size` bytes, and `proc_listallpids`
        // writes at most `size` bytes of `pid_t` into it. It returns how many PIDs it wrote.
        #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
        let listed = unsafe { proc_listallpids(buffer.as_mut_ptr().cast::<c_void>(), size) };
        let listed = usize::try_from(listed).unwrap_or(0).min(buffer.len());
        buffer.truncate(listed);
        buffer
            .into_iter()
            .filter_map(|pid| u32::try_from(pid).ok().filter(|&pid| pid > 0))
            .collect()
    }

    /// Reads `flavor` of process `pid` into `out`, which must be that flavor's C struct: `None`
    /// unless the kernel filled it whole.
    fn read<T>(pid: u32, flavor: i32, out: &mut T) -> Option<()> {
        let pid = i32::try_from(pid).ok()?;
        let size = i32::try_from(size_of::<T>()).ok()?;
        // SAFETY: `out` is a live, writable `T` of `size` bytes, and `proc_pidinfo` writes at most
        // `size` bytes into it. It returns how many it wrote, or 0 or less. Every `T` passed here
        // is a `#[repr(C)]` struct of integers and byte arrays, valid for any bytes written.
        #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
        let written = unsafe {
            proc_pidinfo(
                pid,
                flavor,
                0,
                std::ptr::from_mut(out).cast::<c_void>(),
                size,
            )
        };
        (written == size).then_some(())
    }

    /// A NUL-padded C string, unless empty or not UTF-8.
    fn text(bytes: &[u8]) -> Option<String> {
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        let text = std::str::from_utf8(bytes.get(..end)?).ok()?;
        (!text.is_empty()).then(|| text.to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
mod sys {
    use super::{ProcessInfo, ShortInfo};

    pub fn short_info(_pid: u32) -> Option<ShortInfo> {
        None
    }

    pub fn info(_pid: u32) -> Option<ProcessInfo> {
        None
    }

    pub fn path(_pid: u32) -> Option<String> {
        None
    }

    pub fn pids() -> Vec<u32> {
        Vec::new()
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn reads_this_process() {
        let exe = std::env::current_exe().unwrap();
        let file_name = exe.file_name().unwrap().to_str().unwrap();
        let me = info(std::process::id()).expect("this process");
        // The kernel keeps only the first bytes of a long executable name.
        assert!(file_name.starts_with(&me.name), "{} / {file_name}", me.name);
        assert_eq!(me.parent, std::os::unix::process::parent_id());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros();
        assert!(u128::from(me.started_micros) <= now);
        let path = path(std::process::id()).expect("this executable");
        assert_eq!(
            std::fs::canonicalize(path).unwrap(),
            std::fs::canonicalize(exe).unwrap()
        );
    }

    /// The child of `parent` running `exe`, once it runs it: `None` if none does by a deadline.
    ///
    /// A child forked to run a program is first a copy of its parent (named like it), and sets
    /// up what it needs, such as its controlling terminal or its process group, before it
    /// executes the program. Matching the executable's path finds the intended process, and only
    /// once that setup is done.
    fn child_running(parent: u32, exe: &str) -> Option<u32> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let child = pids().into_iter().find(|&pid| {
                short_info(pid).is_some_and(|i| i.parent == parent)
                    && path(pid).as_deref() == Some(exe)
            });
            if child.is_some() || Instant::now() >= deadline {
                return child;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `terminal` is set exactly when the process has a controlling terminal: this test process
    /// has one when `/dev/tty` opens, and a process `script` starts in a pseudo-terminal has one.
    /// `script`'s child takes the terminal before it executes `sleep`, so it is read once it runs
    /// `sleep`, not while it is still a copy of `script`.
    #[test]
    fn a_process_has_a_terminal_exactly_when_it_has_a_controlling_one() {
        let me = info(std::process::id()).expect("this process");
        assert_eq!(me.terminal, std::fs::File::open("/dev/tty").is_ok());

        let mut script = std::process::Command::new("/usr/bin/script")
            .args(["-q", "/dev/null", "/bin/sleep", "5"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let sleeper = child_running(script.id(), "/bin/sleep").and_then(info);
        let _ = script.kill();
        let _ = script.wait();
        let sleeper = sleeper.expect("script's child");
        assert!(sleeper.terminal, "{sleeper:?}");
    }

    /// `group_leader` is set for a process started in a group of its own, as a shell's job is,
    /// and not for one that joins its parent's group, as a script's command does.
    #[test]
    fn a_process_leads_its_group_exactly_when_it_was_started_in_one() {
        use std::os::unix::process::CommandExt;

        let mut leader = std::process::Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .unwrap();
        let mut member = std::process::Command::new("/bin/sleep")
            .arg("5")
            .process_group(leader.id().try_into().unwrap())
            .spawn()
            .unwrap();
        let leader_info = info(leader.id());
        let member_info = info(member.id());
        for child in [&mut leader, &mut member] {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(leader_info.expect("the leader").group_leader);
        assert!(!member_info.expect("the member").group_leader);
    }

    #[test]
    fn lists_this_process_and_launchd() {
        let pids = pids();
        assert!(pids.contains(&std::process::id()), "{} PIDs", pids.len());
        assert!(pids.contains(&1));
        assert!(
            !pids.contains(&0),
            "the kernel task is not a process to read"
        );
    }

    #[test]
    fn reads_the_short_info_of_this_process() {
        let me = short_info(std::process::id()).expect("this process");
        let full = info(std::process::id()).expect("this process");
        assert_eq!(me.parent, full.parent);
        // `p_comm` (16 bytes) is a prefix of `p_name` (32).
        assert!(
            full.name.starts_with(&me.name),
            "{} / {}",
            me.name,
            full.name
        );
    }

    #[test]
    fn a_root_owned_process_has_short_info_and_a_path_but_no_full_info() {
        // `launchd`, PID 1, belongs to root.
        let launchd = short_info(1).expect("launchd's name and parent");
        assert_eq!(launchd.name, "launchd");
        assert_eq!(launchd.parent, 0);
        assert_eq!(launchd.uid, 0);
        assert_eq!(path(1).as_deref(), Some("/sbin/launchd"));
        if !running_as_root() {
            assert_eq!(info(1), None);
        }
    }

    /// Whether this test runs as root: a file it creates belongs to root.
    fn running_as_root() -> bool {
        use std::os::unix::fs::MetadataExt;
        let file = std::env::temp_dir().join(format!("nakama-proc-uid-{}", std::process::id()));
        std::fs::write(&file, b"").unwrap();
        let uid = std::fs::metadata(&file).unwrap().uid();
        let _ = std::fs::remove_file(&file);
        uid == 0
    }

    #[test]
    fn a_missing_process_reads_as_none() {
        // Above any PID the system hands out, and above `i32::MAX`.
        for pid in [i32::MAX.unsigned_abs(), u32::MAX] {
            assert_eq!(info(pid), None, "{pid}");
            assert_eq!(short_info(pid), None, "{pid}");
            assert_eq!(path(pid), None, "{pid}");
        }
    }

    #[test]
    fn a_read_is_one_system_call() {
        // Never `ps`, which takes milliseconds to start. A loose bound for a loaded machine.
        const RUNS: u32 = 1_000;
        let pid = std::process::id();
        let started = Instant::now();
        for _ in 0..RUNS {
            assert!(short_info(pid).is_some());
            assert!(info(pid).is_some());
            assert!(path(pid).is_some());
        }
        let each = started.elapsed() / RUNS;
        println!("short info, info and path: {each:?} for the three");
        assert!(each < Duration::from_millis(1), "{each:?}");
    }
}
