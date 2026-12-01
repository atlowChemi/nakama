//! Which app launched a session (PRD 03 FR-17): Claude Desktop, a terminal app, an IDE, or another
//! launcher.
//!
//! The backend walks the agent process's ancestry when it first sees the session's PID
//! ([`of_process`]) and keeps the answer with the session ([`crate::store`]). Nothing is read but
//! the process table: each ancestor's name and executable path, through [`nakama_proc`]. Never another
//! app's files, and never a process's arguments or environment.
//!
//! [`resolve`] decides from the chain alone, so fixtures test it:
//!
//! - An agent whose own executable is Claude Desktop's bundled copy of Claude Code (under
//!   [`DESKTOP_AGENT_DIR`]) is a Desktop session, even once Desktop has quit and its `disclaimer`
//!   wrapper was handed to `launchd` (probe ING-P1). So is one started from such an agent's shell
//!   (a `claude -p`): the nearest ancestor that is Desktop's agent counts as Desktop.
//! - Otherwise the nearest ancestor that runs from an app bundle names the launcher: the
//!   outermost `.app` folder in its path, so an IDE's helper app
//!   (`Visual Studio Code.app/…/Code Helper (Plugin).app`) counts as the IDE. Known bundles map
//!   to Claude Desktop, a terminal or an IDE; any other bundle is another launcher, by its name.
//! - An ancestor that is a terminal multiplexer, remote shell or terminal server outside any bundle
//!   (`tmux`, whose server `launchd` adopts, or iTerm's session server) names the launcher when no
//!   bundle is nearer.
//! - Anything else is unknown: `None`.
//!
//! A PID can be reused once its process exits, so an ancestry is only trusted when the process
//! now holding the PID started no later than the event that reported it.
//!
//! Ancestors owned by another user are still read: `login`, between a terminal app and its shell,
//! runs as root. Only the agent's start time needs the full process info ([`nakama_proc`]).

use std::collections::HashMap;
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
    if is_desktop_agent(agent) {
        return Some(desktop());
    }
    ancestors.iter().find_map(|ancestor| {
        // A `claude -p` started from a Desktop session's shell runs under Desktop's agent.
        if is_desktop_agent(ancestor) {
            return Some(desktop());
        }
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

/// Whether `process` is Claude Desktop's own copy of Claude Code.
fn is_desktop_agent(process: &Ancestor) -> bool {
    process
        .path
        .as_deref()
        .is_some_and(|path| path.contains(DESKTOP_AGENT_DIR))
}

fn desktop() -> Launcher {
    Launcher::new(LauncherKind::ClaudeDesktop, "Claude Desktop")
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
        "Claude" => desktop(),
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

/// A terminal multiplexer, remote shell or terminal server outside any app bundle, by its
/// executable's name. iTerm's session server runs from iTerm's support folder, not its bundle,
/// and `launchd` adopts it when iTerm restores sessions after a restart.
fn multiplexer(name: &str) -> Option<Launcher> {
    if name.starts_with("iTermServer") {
        return Some(Launcher::new(LauncherKind::Terminal, "iTerm"));
    }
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
/// belongs to a process started after `seen_at` (reused), when it is `launchd` or no process
/// (PID 1 or 0), or when nothing in the chain is known.
#[must_use]
pub fn of_process(pid: u32, seen_at: Timestamp) -> Option<Launcher> {
    of_process_in(&LiveTable, pid, seen_at)
}

/// [`of_process`], reading `table`.
fn of_process_in(table: &impl ProcessTable, pid: u32, seen_at: Timestamp) -> Option<Launcher> {
    LauncherCache::default().of_process_in(table, pid, seen_at)
}

/// [`of_process`], remembering each process's answer: asked again about the same process (the
/// same PID and start time), it reads only the agent's start time, not its whole ancestry.
#[derive(Debug, Default)]
pub struct LauncherCache {
    known: HashMap<u32, (Timestamp, Option<Launcher>)>,
}

impl LauncherCache {
    /// How many processes are remembered at most; past that, the cache starts over.
    const CAPACITY: usize = 1024;

    /// [`of_process`], from the cache when the process was asked about before.
    pub fn of_process(&mut self, pid: u32, seen_at: Timestamp) -> Option<Launcher> {
        self.of_process_in(&LiveTable, pid, seen_at)
    }

    fn of_process_in(
        &mut self,
        table: &impl ProcessTable,
        pid: u32,
        seen_at: Timestamp,
    ) -> Option<Launcher> {
        if pid <= 1 {
            return None;
        }
        let started = table.started(pid)?;
        if reused(started, seen_at) {
            return None;
        }
        if let Some((at, launcher)) = self.known.get(&pid)
            && *at == started
        {
            return launcher.clone();
        }
        let launcher = resolve(&ancestry(table, pid)?);
        if self.known.len() >= Self::CAPACITY {
            self.known.clear();
        }
        self.known.insert(pid, (started, launcher.clone()));
        launcher
    }
}

/// Whether a process started at `started` cannot be the one an event seen at `seen_at` reported:
/// it started after the event, so the PID was another process's then.
fn reused(started: Timestamp, seen_at: Timestamp) -> bool {
    started > seen_at
}

/// The ancestry of `pid`, itself first. Every process the table can name is included, owned by
/// the user or not (`login`, which starts a terminal's shell, runs as root). `None` when `pid`
/// itself cannot be read.
fn ancestry(table: &impl ProcessTable, pid: u32) -> Option<Vec<Ancestor>> {
    let agent = table.entry(pid)?;
    let mut parent = agent.parent;
    let mut chain = vec![Ancestor {
        name: agent.name,
        path: table.path(pid),
    }];
    while parent > 1 && chain.len() <= MAX_ANCESTORS {
        let Some(entry) = table.entry(parent) else {
            break;
        };
        chain.push(Ancestor {
            name: entry.name,
            path: table.path(parent),
        });
        parent = entry.parent;
    }
    Some(chain)
}

/// One process's name and parent, as the process table gives them for any process.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    parent: u32,
}

/// The process table: the live one, or a fixture.
trait ProcessTable {
    /// When the process started. Readable for the user's own processes only.
    fn started(&self, pid: u32) -> Option<Timestamp>;
    /// Its name and parent, whoever owns it.
    fn entry(&self, pid: u32) -> Option<Entry>;
    /// Its executable's path, whoever owns it.
    fn path(&self, pid: u32) -> Option<String>;
}

/// The live process table, through [`nakama_proc`].
#[derive(Debug)]
struct LiveTable;

impl ProcessTable for LiveTable {
    fn started(&self, pid: u32) -> Option<Timestamp> {
        nakama_proc::info(pid).map(|info| Timestamp::from_micros(info.started_micros))
    }

    fn entry(&self, pid: u32) -> Option<Entry> {
        nakama_proc::short_info(pid).map(|info| Entry {
            name: info.name,
            parent: info.parent,
        })
    }

    fn path(&self, pid: u32) -> Option<String> {
        nakama_proc::path(pid)
    }
}
