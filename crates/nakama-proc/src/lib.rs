//! The macOS process table, one process at a time: a process's name, parent and start time
//! ([`info`]) and its executable path ([`path`]).
//!
//! Read with `libproc`, part of libSystem, which every macOS program links: no extra crate, no
//! filesystem, and never `ps`, so each read is one system call of a few microseconds and safe to
//! make on the hook path. This crate is Nakama's one binding to it, and so its one `unsafe`
//! surface: the hook helper names an unrecognized agent with it (PRD 04 FR-13), and the backend
//! walks a session's ancestry with it to find its launcher (PRD 03 FR-17).
//!
//! Nakama runs on macOS. Elsewhere every read is `None`.

/// One process, as the process table describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    /// The process name the kernel keeps: up to 32 bytes of the executable's name as it was
    /// started (`p_name`), else up to 16 (`p_comm`).
    pub name: String,
    /// The parent's PID.
    pub parent: u32,
    /// When the process started, in microseconds since the Unix epoch.
    pub started_micros: u64,
}

/// The process `pid`: `None` if it does not exist, cannot be read, or has no UTF-8 name.
#[must_use]
pub fn info(pid: u32) -> Option<ProcessInfo> {
    sys::info(pid)
}

/// The executable path of process `pid`: `None` if it cannot be read or is not UTF-8.
#[must_use]
pub fn path(pid: u32) -> Option<String> {
    sys::path(pid)
}

#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::c_void;

    use super::ProcessInfo;

    /// `PROC_PIDTBSDINFO`: a process's `proc_bsdinfo`.
    const PROC_PIDTBSDINFO: i32 = 3;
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

    #[expect(
        unsafe_code,
        reason = "libSystem's libproc: the process table with no extra crate and no `ps`"
    )]
    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    }

    pub fn info(pid: u32) -> Option<ProcessInfo> {
        let pid = i32::try_from(pid).ok()?;
        let mut info = BsdInfo::default();
        let size = i32::try_from(size_of::<BsdInfo>()).ok()?;
        // SAFETY: `info` is a live, writable `proc_bsdinfo` of `size` bytes, and `proc_pidinfo`
        // writes at most `size` bytes into it. It returns how many it wrote, or 0 or less.
        #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
        let written = unsafe {
            proc_pidinfo(
                pid,
                PROC_PIDTBSDINFO,
                0,
                (&raw mut info).cast::<c_void>(),
                size,
            )
        };
        if written != size {
            return None;
        }
        let name = text(&info.name).or_else(|| text(&info.comm))?;
        Some(ProcessInfo {
            name,
            parent: info.ppid,
            started_micros: info
                .start_sec
                .saturating_mul(1_000_000)
                .saturating_add(info.start_usec),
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
    use super::ProcessInfo;

    pub fn info(_pid: u32) -> Option<ProcessInfo> {
        None
    }

    pub fn path(_pid: u32) -> Option<String> {
        None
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

    #[test]
    fn a_missing_process_reads_as_none() {
        // Above any PID the system hands out, and above `i32::MAX`.
        for pid in [i32::MAX.unsigned_abs(), u32::MAX] {
            assert_eq!(info(pid), None, "{pid}");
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
            assert!(info(pid).is_some());
            assert!(path(pid).is_some());
        }
        let each = started.elapsed() / RUNS;
        println!("info and path: {each:?} per pair");
        assert!(each < Duration::from_millis(1), "{each:?}");
    }
}
