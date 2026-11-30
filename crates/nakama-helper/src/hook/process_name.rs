//! A process's name, for a hook run by a tool the environment does not name (PRD 04 FR-13).
//!
//! Read with one system call, never by starting `ps`: the hook path starts no process. Only
//! [`super::guards`] asks, and only when no environment marker says what ran the hook, so a
//! Claude Code run never pays for it.

/// The name of process `pid`, cut to [`MAX_CHARS`] characters: `None` if it cannot be read or is
/// not UTF-8.
pub fn of(pid: u32) -> Option<String> {
    let name = read(pid)?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.chars().take(MAX_CHARS).collect())
}

/// The longest name forwarded. macOS keeps at most 32 bytes (`2 * MAXCOMLEN`), Linux 15.
const MAX_CHARS: usize = 64;

#[cfg(target_os = "macos")]
fn read(pid: u32) -> Option<String> {
    /// Room for the name `proc_name` returns: at most `2 * MAXCOMLEN` (32) bytes and a NUL.
    const BUFFER_LEN: u32 = 64;

    // `proc_name` is part of libSystem (`<libproc.h>`), which every macOS program links.
    #[expect(
        unsafe_code,
        reason = "libSystem's proc_name: a process's name with no extra crate and no `ps`"
    )]
    unsafe extern "C" {
        fn proc_name(pid: i32, buffer: *mut u8, buffer_size: u32) -> i32;
    }

    let pid = i32::try_from(pid).ok()?;
    let mut buffer = [0_u8; BUFFER_LEN as usize];
    // SAFETY: `buffer` is a live, writable array of `BUFFER_LEN` bytes, and `proc_name` writes at
    // most `buffer_size` bytes into it. It returns the name's length, or 0 or less on failure.
    #[expect(unsafe_code, reason = "the call itself; see the SAFETY note")]
    let written = unsafe { proc_name(pid, buffer.as_mut_ptr(), BUFFER_LEN) };
    let written = usize::try_from(written).ok().filter(|&len| len > 0)?;
    let name = buffer.get(..written)?;
    let name = name.split(|&byte| byte == 0).next().unwrap_or(name);
    String::from_utf8(name.to_vec()).ok()
}

#[cfg(target_os = "linux")]
fn read(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn read(_pid: u32) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_process_name() {
        let expected = std::env::current_exe()
            .ok()
            .and_then(|path| path.file_name()?.to_str().map(str::to_owned))
            .expect("the test binary's name");
        let name = of(std::process::id()).expect("a name");
        // The kernel may keep only the first bytes of a long executable name.
        assert!(!name.is_empty());
        assert!(
            expected.starts_with(&name),
            "{name:?} is not a prefix of {expected:?}"
        );
    }

    #[test]
    fn reading_a_name_starts_no_process() {
        // One system call, not `ps`, which takes milliseconds to start. Debug build, loose bound.
        const RUNS: u32 = 1_000;
        let pid = std::process::id();
        let started = std::time::Instant::now();
        for _ in 0..RUNS {
            assert!(of(pid).is_some());
        }
        let each = started.elapsed() / RUNS;
        println!("process name: {each:?} per read");
        assert!(each < std::time::Duration::from_millis(1), "{each:?}");
    }

    #[test]
    fn a_missing_process_has_no_name() {
        // Above any PID the system hands out, and above `i32::MAX`.
        assert_eq!(of(i32::MAX.unsigned_abs()), None);
        assert_eq!(of(u32::MAX), None);
    }
}
