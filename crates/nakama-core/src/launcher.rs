//! Which app launched a session (PRD 03 FR-17): Claude Desktop, a terminal app, an IDE, or another
//! launcher.
//!
//! The backend walks the agent process's ancestry when it first sees the session's PID
//! ([`of_process`]) and keeps the answer with the session ([`crate::store`]). Nothing is read but
//! the process table: each ancestor's name and executable path, through `libproc`. Never another
//! app's files, and never a process's arguments or environment.
//!
//! [`resolve`] decides from the chain alone, so fixtures test it:
//!
//! - An agent whose own executable is Claude Desktop's bundled copy of Claude Code (under
//!   [`DESKTOP_AGENT_DIR`]) is a Desktop session, even once Desktop has quit and its `disclaimer`
//!   wrapper was handed to `launchd` (probe ING-P1).
//! - Otherwise the nearest ancestor that runs from an app bundle names the launcher: the
//!   outermost `.app` folder in its path, so an IDE's helper app
//!   (`Visual Studio Code.app/…/Code Helper (Plugin).app`) counts as the IDE. Known bundles map
//!   to Claude Desktop, a terminal or an IDE; any other bundle is another launcher, by its name.
//! - An ancestor that is a terminal multiplexer or remote shell outside any bundle (`tmux`, whose
//!   server `launchd` adopts) names the launcher when no bundle is nearer.
//! - Anything else is unknown: `None`.
//!
//! A PID can be reused once its process exits, so an ancestry is only trusted when the process
//! now holding the PID started no later than the event that reported it.

use std::path::Path;

use nakama_schema::Timestamp;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Where Claude Desktop keeps its own copy of Claude Code, relative to the home directory (probe
/// ING-P1: `~/Library/Application Support/Claude/claude-code/<version>/claude.app`). Matched
/// anywhere in the agent's executable path, so the home directory need not be known.
pub const DESKTOP_AGENT_DIR: &str = "/Library/Application Support/Claude/claude-code/";

/// How many processes above the agent are looked at, at most.
const MAX_ANCESTORS: usize = 32;

/// What kind of app launched a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LauncherKind {
    /// Claude Desktop.
    ClaudeDesktop,
    /// A terminal app, or a terminal multiplexer or remote shell (`tmux`, `ssh`).
    Terminal,
    /// An IDE or editor.
    Ide,
    /// Any other app, such as another agent app.
    Other,
}

/// The app that launched a session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Launcher {
    /// What kind of app it is.
    pub kind: LauncherKind,
    /// Its name as shown, such as `Claude Desktop`, `Terminal` or `VS Code`; for another app, its
    /// bundle's name.
    pub name: String,
}

impl Launcher {
    fn new(kind: LauncherKind, name: &str) -> Self {
        Self {
            kind,
            name: name.to_owned(),
        }
    }
}

/// One process in an agent's ancestry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    /// The process's name, as the kernel keeps it.
    pub name: String,
    /// Its executable's path, when it could be read.
    pub path: Option<String>,
}

/// The launcher of the agent whose ancestry is `chain`: the agent first, then its parent, and so
/// on up. `None` when nothing in it is known (module docs).
#[must_use]
pub fn resolve(chain: &[Ancestor]) -> Option<Launcher> {
    let (agent, ancestors) = chain.split_first()?;
    if agent
        .path
        .as_deref()
        .is_some_and(|path| path.contains(DESKTOP_AGENT_DIR))
    {
        return Some(Launcher::new(LauncherKind::ClaudeDesktop, "Claude Desktop"));
    }
    ancestors.iter().find_map(|ancestor| {
        if let Some(bundle) = ancestor.path.as_deref().and_then(outermost_bundle) {
            return Some(from_bundle(bundle));
        }
        let executable = ancestor
            .path
            .as_deref()
            .and_then(|path| Path::new(path).file_name()?.to_str())
            .unwrap_or(&ancestor.name);
        multiplexer(executable).or_else(|| multiplexer(&ancestor.name))
    })
}

/// The name of the outermost app bundle in `path` (`Visual Studio Code` for
/// `/Applications/Visual Studio Code.app/Contents/…`), if it runs from one.
fn outermost_bundle(path: &str) -> Option<&str> {
    path.split('/').find_map(|component| {
        let stem = component.strip_suffix(".app")?;
        (!stem.is_empty()).then_some(stem)
    })
}

/// The launcher an app bundle names.
fn from_bundle(bundle: &str) -> Launcher {
    const TERMINALS: &[&str] = &[
        "Alacritty",
        "Ghostty",
        "Hyper",
        "kitty",
        "Rio",
        "Tabby",
        "Warp",
        "WezTerm",
    ];
    const IDES: &[&str] = &[
        "Android Studio",
        "Cursor",
        "Fleet",
        "Nova",
        "Sublime Text",
        "VSCodium",
        "Windsurf",
        "Xcode",
        "Zed",
        "Zed Preview",
    ];
    /// The `JetBrains` IDEs, whose bundle names carry an edition (`IntelliJ IDEA CE`).
    const IDE_PREFIXES: &[&str] = &[
        "CLion",
        "DataGrip",
        "GoLand",
        "IntelliJ IDEA",
        "PhpStorm",
        "PyCharm",
        "Rider",
        "RubyMine",
        "RustRover",
        "WebStorm",
    ];
    match bundle {
        "Claude" => Launcher::new(LauncherKind::ClaudeDesktop, "Claude Desktop"),
        "Terminal" => Launcher::new(LauncherKind::Terminal, "Terminal"),
        "iTerm" | "iTerm2" => Launcher::new(LauncherKind::Terminal, "iTerm"),
        "Visual Studio Code" => Launcher::new(LauncherKind::Ide, "VS Code"),
        "Visual Studio Code - Insiders" => Launcher::new(LauncherKind::Ide, "VS Code Insiders"),
        _ if TERMINALS.contains(&bundle) => Launcher::new(LauncherKind::Terminal, bundle),
        _ if IDES.contains(&bundle)
            || IDE_PREFIXES.iter().any(|prefix| bundle.starts_with(prefix)) =>
        {
            Launcher::new(LauncherKind::Ide, bundle)
        }
        _ => Launcher::new(LauncherKind::Other, bundle),
    }
}

/// A terminal multiplexer or remote shell outside any app bundle, by its executable's name.
fn multiplexer(name: &str) -> Option<Launcher> {
    let shown = match name {
        "tmux" => "tmux",
        "screen" => "screen",
        "zellij" => "Zellij",
        "sshd" | "sshd-session" => "SSH",
        "mosh-server" => "Mosh",
        _ => return None,
    };
    Some(Launcher::new(LauncherKind::Terminal, shown))
}

/// The launcher of the process `pid`, which an event seen at `seen_at` reported: its ancestry
/// from the live process table, [`resolve`]d. `None` when the process is gone, when the PID now
/// belongs to a process started after `seen_at` (reused), or when nothing in the chain is known.
#[must_use]
pub fn of_process(pid: u32, seen_at: Timestamp) -> Option<Launcher> {
    let (started, chain) = ancestry(pid)?;
    if started > seen_at {
        return None;
    }
    resolve(&chain)
}

/// The ancestry of `pid`, itself first, and when it started. `None` when it cannot be read.
fn ancestry(pid: u32) -> Option<(Timestamp, Vec<Ancestor>)> {
    let agent = libproc::info(pid)?;
    let started = agent.started;
    let mut parent = agent.parent;
    let mut chain = vec![agent.ancestor(pid)];
    while parent > 1 && chain.len() <= MAX_ANCESTORS {
        let Some(info) = libproc::info(parent) else {
            break;
        };
        let next = info.parent;
        chain.push(info.ancestor(parent));
        parent = next;
    }
    Some((started, chain))
}

/// What the process table says about one process.
#[derive(Debug)]
struct ProcessInfo {
    name: String,
    parent: u32,
    started: Timestamp,
}

impl ProcessInfo {
    fn ancestor(self, pid: u32) -> Ancestor {
        Ancestor {
            name: self.name,
            path: libproc::path(pid),
        }
    }
}

#[cfg(target_os = "macos")]
mod libproc {
    //! `libproc`, part of libSystem, which every macOS program links: no extra crate, and no `ps`.

    use std::ffi::c_void;

    use nakama_schema::Timestamp;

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

    #[expect(
        unsafe_code,
        reason = "libSystem's libproc: the process table with no extra crate and no `ps`"
    )]
    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, size: i32) -> i32;
        fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    }

    pub(super) fn info(pid: u32) -> Option<ProcessInfo> {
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
        let micros = info
            .start_sec
            .saturating_mul(1_000_000)
            .saturating_add(info.start_usec);
        Some(ProcessInfo {
            name,
            parent: info.ppid,
            started: Timestamp::from_micros(micros),
        })
    }

    pub(super) fn path(pid: u32) -> Option<String> {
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
mod libproc {
    //! Nakama runs on macOS; elsewhere no ancestry is read.

    use super::ProcessInfo;

    pub(super) fn info(_pid: u32) -> Option<ProcessInfo> {
        None
    }

    pub(super) fn path(_pid: u32) -> Option<String> {
        None
    }
}
