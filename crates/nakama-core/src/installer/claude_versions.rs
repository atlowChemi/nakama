//! Which Claude Code versions read `~/.claude/settings.json` (INS-8, spec question Q45).
//!
//! Two copies of Claude Code read the same file and update on their own schedules: the terminal's
//! `claude`, and the copy Claude Desktop bundles. One hook plan serves both, so it is made for the
//! older of the two ([`ClaudeCodeVersions::planned`]). Nothing here starts a process:
//!
//! - **The terminal's version** is the version of the `claude` the user runs ([`installed`],
//!   spec question Q59). The native installer's `~/.local/bin/claude` decides when it exists.
//!   Otherwise the newest version among every other install found decides: the version managers'
//!   ([`Paths::claude_installs`]: nvm, fnm, mise, asdf, Volta), then `PATH` order, then
//!   `~/.claude/local`, Homebrew's and `/usr/local`'s ([`Paths::claude_launchers`]). An app
//!   started from the Finder has only launchd's minimal `PATH`, so it cannot tell which of them a
//!   shell runs, and an install left behind stops updating: the newest is the likeliest in use,
//!   and a stale copy, such as an old Homebrew npm install, does not hold the plan's events back.
//!   Their form still follows the oldest install found ([`ClaudeCodeVersions::planned_form`]),
//!   since the newest may not be the one in use and exec form needs a reader with `args`. The
//!   version is read from where the launcher leads, in a known layout only: the
//!   native installer's `…/claude/versions/<version>`, a Homebrew cask's
//!   `Caskroom/claude-code/<version>/`, or the `package.json` of Claude Code's npm package (an npm
//!   install's `cli.js` or `bin/claude.exe`, or the wrapper script of an install in
//!   `~/.claude/local`). A version-like folder anywhere else in a path (a Node or tool manager's)
//!   is never taken for Claude Code's.
//! - **Running agents** ([`running`]) add theirs, from the process table: each process's
//!   executable path, never its arguments, environment or files. A terminal agent still running an
//!   older version reads the file too. Claude Desktop's agents run from
//!   [`DESKTOP_AGENT_DIR`]`<version>/`, which is the only place Desktop's version shows (Q45).
//!
//! When Desktop runs no agent, its version is unknown and the plan follows the terminal's alone
//! (Q45's fallback). When neither is known, or the oldest reader is older than
//! [`OLDEST_SUPPORTED`], the version is unknown, and the hooks target changes nothing installed
//! (PRD 05 FR-11a); the status names the reader that is too old ([`ClaudeCodeVersions::unsupported`]).

use std::path::{Path, PathBuf};

use nakama_schema::Timestamp;
use serde::Serialize;

use crate::installer::paths::{Installs, Paths};
use crate::installer::targets::claude_hooks::{ClaudeCodeVersion, OLDEST_SUPPORTED};
use crate::launcher::DESKTOP_AGENT_DIR;

/// The npm package Claude Code ships as.
const NPM_PACKAGE: &str = "@anthropic-ai/claude-code";

/// Where an npm install's `package.json` sits, relative to a folder that holds its
/// `node_modules` (the wrapper script of an install in `~/.claude/local`).
const NPM_PACKAGE_JSON: &str = "node_modules/@anthropic-ai/claude-code/package.json";

/// How many installs of one version manager that have `claude` are read, at most. Every install
/// folder costs one `lstat`; this bounds the files read after that.
const MAX_INSTALLS: usize = 64;

/// How many folders above an npm install's `cli.js` or `bin/claude.exe` its `package.json` may be.
const PACKAGE_DEPTH: usize = 2;

/// The executable names Claude Code runs as: the native installer's and Desktop's `claude`, and
/// the npm package's `bin/claude.exe` (since 2.1.113).
const EXECUTABLE_NAMES: [&str; 2] = ["claude", "claude.exe"];

/// Where a running Claude Code came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeKind {
    /// Claude Desktop's bundled copy.
    Desktop,
    /// Any other `claude`: a terminal, an IDE, a script.
    Terminal,
}

/// A running Claude Code process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeProcess {
    pub pid: u32,
    pub kind: ClaudeKind,
    /// Its version, when its executable's layout names one.
    pub version: Option<ClaudeCodeVersion>,
    /// When it started; `None` when the process table did not say.
    pub started: Option<Timestamp>,
    /// Whether it runs in a terminal (has a controlling terminal). A session in a terminal does;
    /// so does a `claude` subcommand run there. One an app started (an MCP server) does not.
    pub terminal: bool,
    /// Whether the user started it at a shell's prompt: its parent is a shell ([`is_shell`]) and
    /// it leads its own process group, as a shell with job control makes each command line it
    /// runs. One another tool started (`claude mcp serve` from an editor's helper) is not, and
    /// neither is one a script runs (`bash script.sh` running `claude -p`), which joins the
    /// script's group. A wrapper script that runs `claude` without `exec` looks like any other
    /// script, so its `claude` is not either.
    pub at_prompt: bool,
}

/// Shells, by the process name the kernel keeps (a login shell's has a leading `-`).
const SHELLS: [&str; 12] = [
    "zsh", "bash", "sh", "fish", "dash", "ksh", "tcsh", "csh", "nu", "xonsh", "elvish", "pwsh",
];

/// Whether a process named `name` is a shell.
#[must_use]
pub fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name.trim_start_matches('-'))
}

/// One Claude Code that reads `settings.json`, and where its version was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reader {
    pub version: ClaudeCodeVersion,
    pub kind: ClaudeKind,
    /// The launcher it was read from (`~/.local/bin/claude`); `None` for a running agent's.
    pub launcher: Option<PathBuf>,
}

impl Reader {
    fn older(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(a), Some(b)) => Some(if b.version < a.version { b } else { a }),
            (a, b) => a.or(b),
        }
    }
}

/// The Claude Code versions that read `settings.json`; `None` where unknown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeVersions {
    /// The terminal's: the `claude` the user runs, or an older running terminal agent.
    pub terminal: Option<Reader>,
    /// Claude Desktop's bundled one: the oldest of its running agents.
    pub desktop: Option<Reader>,
    /// The oldest of the terminal's installs found ([`installs`]), when it is older than the one
    /// [`terminal`](Self::terminal) names: the hooks' form follows it ([`planned_form`]).
    ///
    /// [`planned_form`]: Self::planned_form
    pub oldest_install: Option<Reader>,
}

impl ClaudeCodeVersions {
    /// The oldest known reader (Q45), whatever its version.
    #[must_use]
    pub fn oldest(&self) -> Option<&Reader> {
        match (&self.terminal, &self.desktop) {
            (Some(a), Some(b)) => Some(if b.version < a.version { b } else { a }),
            (a, b) => a.as_ref().or(b.as_ref()),
        }
    }

    /// The version the hook plan holds for: the oldest reader's (Q45). `None`, the version unknown,
    /// when no reader is known or the oldest is older than [`OLDEST_SUPPORTED`].
    #[must_use]
    pub fn planned(&self) -> Option<ClaudeCodeVersion> {
        self.oldest()
            .map(|reader| reader.version)
            .filter(|&version| version >= OLDEST_SUPPORTED)
    }

    /// The version the hooks' form follows (Q59): the [`planned`](Self::planned) version, or the
    /// oldest install found when that is older. The newest install may not be the one in use (a
    /// version manager's default may be older), and a reader without `args` cannot run exec form,
    /// so the form is exec only when every install found has it. Extra events are harmless to an
    /// older reader, so the events still follow [`planned`](Self::planned). `None` when that is
    /// unknown.
    #[must_use]
    pub fn planned_form(&self) -> Option<ClaudeCodeVersion> {
        let planned = self.planned()?;
        Some(
            self.oldest_install
                .as_ref()
                .map_or(planned, |install| install.version.min(planned)),
        )
    }

    /// The oldest reader, when it is older than [`OLDEST_SUPPORTED`]: Nakama then leaves its hooks
    /// as they are, and says which Claude Code to update.
    #[must_use]
    pub fn unsupported(&self) -> Option<&Reader> {
        self.oldest()
            .filter(|reader| reader.version < OLDEST_SUPPORTED)
    }

    /// The versions from the launcher the user runs, in `paths` ([`installed`]), and the running
    /// `processes`.
    #[must_use]
    pub fn detect(paths: &Paths, processes: &[ClaudeProcess]) -> Self {
        let installs = installs(paths);
        let installed = newest(&installs).cloned();
        let oldest_install = oldest(&installs)
            .filter(|oldest| {
                installed
                    .as_ref()
                    .is_some_and(|newest| oldest.version < newest.version)
            })
            .cloned();
        let running = |kind| {
            processes
                .iter()
                .filter(move |p| p.kind == kind)
                .filter_map(move |p| {
                    Some(Reader {
                        version: p.version?,
                        kind,
                        launcher: None,
                    })
                })
                .fold(None, |oldest, reader| Reader::older(oldest, Some(reader)))
        };
        Self {
            terminal: Reader::older(installed, running(ClaudeKind::Terminal)),
            desktop: running(ClaudeKind::Desktop),
            oldest_install,
        }
    }
}

/// The terminal's installed `claude`, as a reader (Q59): the newest of [`installs`]. `None` when
/// none names a version.
#[must_use]
pub fn installed(paths: &Paths) -> Option<Reader> {
    newest(&installs(paths)).cloned()
}

/// The terminal's installs that name a version (Q59), in order: the native installer's alone
/// when it exists, whatever it names; otherwise the version managers' installs, then
/// [`Paths::claude_launchers`]. Reads a few folders, one level deep, and runs nothing.
#[must_use]
pub fn installs(paths: &Paths) -> Vec<Reader> {
    let reader = |launcher: PathBuf| {
        Some(Reader {
            version: installed_version(&launcher)?,
            kind: ClaudeKind::Terminal,
            launcher: Some(launcher),
        })
    };
    if std::fs::symlink_metadata(&paths.claude_native).is_ok() {
        return reader(paths.claude_native.clone()).into_iter().collect();
    }
    paths
        .claude_installs
        .iter()
        .flat_map(managed_launchers)
        .chain(paths.claude_launchers.iter().cloned())
        .filter_map(reader)
        .collect()
}

/// The newest of `readers`, the earlier on a tie.
fn newest(readers: &[Reader]) -> Option<&Reader> {
    readers.iter().reduce(|newest, reader| {
        if reader.version > newest.version {
            reader
        } else {
            newest
        }
    })
}

/// The oldest of `readers`, the earlier on a tie.
fn oldest(readers: &[Reader]) -> Option<&Reader> {
    readers.iter().reduce(|oldest, reader| {
        if reader.version < oldest.version {
            reader
        } else {
            oldest
        }
    })
}

/// Where `claude` is in a version manager's installs, in name order: only installs that have it
/// (one `lstat` each), at most [`MAX_INSTALLS`] of them, and none when the folder is missing.
fn managed_launchers(installs: &Installs) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(&installs.folder) else {
        return Vec::new();
    };
    let mut launchers: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(installs.launcher))
        .filter(|launcher| std::fs::symlink_metadata(launcher).is_ok())
        .take(MAX_INSTALLS)
        .collect();
    launchers.sort();
    launchers
}

/// The version a real (links followed) path names in one of Claude Code's own layouts: the
/// native installer's `…/claude/versions/<version>`, a Homebrew cask's
/// `…/Caskroom/claude-code/<version>/…`, or Desktop's [`DESKTOP_AGENT_DIR`]`<version>/…`.
fn version_in_layout(path: &str) -> Option<ClaudeCodeVersion> {
    if let Some((_, rest)) = path.split_once(DESKTOP_AGENT_DIR) {
        return rest.split('/').next().and_then(ClaudeCodeVersion::parse);
    }
    if let Some((_, rest)) = path.split_once("/Caskroom/claude-code/") {
        return rest.split('/').next().and_then(ClaudeCodeVersion::parse);
    }
    let path = Path::new(path);
    path.parent()
        .is_some_and(|dir| dir.ends_with("claude/versions"))
        .then(|| {
            path.file_name()?
                .to_str()
                .and_then(ClaudeCodeVersion::parse)
        })
        .flatten()
}

/// Whether `exe`, a process's executable path, is Claude Code, which, and its version when its
/// layout names one: Desktop's bundled copy (under [`DESKTOP_AGENT_DIR`]), the native installer's
/// or a cask's, or any executable named `claude` or `claude.exe`. An npm install before 2.1.113
/// runs as `node`, which this cannot tell apart.
#[must_use]
pub fn classify(exe: &str) -> Option<(ClaudeKind, Option<ClaudeCodeVersion>)> {
    if exe.contains(DESKTOP_AGENT_DIR) {
        return Some((ClaudeKind::Desktop, version_in_layout(exe)));
    }
    let path = Path::new(exe);
    let native = path
        .parent()
        .is_some_and(|dir| dir.ends_with("claude/versions"));
    let name = path.file_name()?.to_str()?;
    (native || EXECUTABLE_NAMES.contains(&name))
        .then(|| (ClaudeKind::Terminal, version_in_layout(exe)))
}

/// The Claude Code processes running as this user, from the process table. Reads each process's
/// executable path, owner, start time and whether it has a terminal; for an npm install's
/// `claude.exe`, its package's `package.json`. A few hundred system calls, no process started.
#[must_use]
pub fn running() -> Vec<ClaudeProcess> {
    running_as(rustix::process::geteuid().as_raw())
}

/// [`running`], for the processes of user `uid`.
fn running_as(uid: u32) -> Vec<ClaudeProcess> {
    nakama_proc::pids()
        .into_iter()
        .filter(|&pid| nakama_proc::short_info(pid).is_some_and(|info| info.uid == uid))
        .filter_map(|pid| {
            let exe = nakama_proc::path(pid)?;
            let (kind, version) = classify(&exe)?;
            let version = version.or_else(|| npm_version_above(Path::new(&exe)));
            let info = nakama_proc::info(pid);
            let at_prompt = info.as_ref().is_some_and(started_at_prompt);
            Some(ClaudeProcess {
                pid,
                kind,
                version,
                started: info
                    .as_ref()
                    .map(|info| Timestamp::from_micros(info.started_micros)),
                terminal: info.is_some_and(|info| info.terminal),
                at_prompt,
            })
        })
        .collect()
}

/// Whether the process `info` describes was started at a shell's prompt
/// ([`ClaudeProcess::at_prompt`]): it leads its own process group, and its parent is a shell.
fn started_at_prompt(info: &nakama_proc::ProcessInfo) -> bool {
    info.group_leader
        && nakama_proc::short_info(info.parent).is_some_and(|parent| is_shell(&parent.name))
}

/// The version an installed launcher leads to, without running it: `None` if it is missing or
/// names none. Follows links to the real file, then reads the version from Claude Code's own
/// layout, or from Claude Code's npm `package.json`: above an npm install's `cli.js` or
/// `bin/claude.exe`, or in the `node_modules` beside a wrapper script (`~/.claude/local/claude`).
#[must_use]
pub fn installed_version(launcher: &Path) -> Option<ClaudeCodeVersion> {
    let real = std::fs::canonicalize(launcher).ok()?;
    if let Some(version) = real.to_str().and_then(version_in_layout) {
        return Some(version);
    }
    npm_version_above(&real).or_else(|| {
        [launcher.parent(), real.parent()]
            .into_iter()
            .flatten()
            .find_map(|dir| npm_version(&dir.join(NPM_PACKAGE_JSON)))
    })
}

/// The version of the npm package `file` is in, from the first `package.json` above it.
fn npm_version_above(file: &Path) -> Option<ClaudeCodeVersion> {
    file.ancestors()
        .skip(1)
        .take(PACKAGE_DEPTH)
        .find_map(|dir| npm_version(&dir.join("package.json")))
}

/// The version in Claude Code's npm `package.json`; `None` for another package's.
fn npm_version(path: &Path) -> Option<ClaudeCodeVersion> {
    let text = std::fs::read_to_string(path).ok()?;
    let package: serde_json::Value = serde_json::from_str(&text).ok()?;
    if package.get("name")?.as_str()? != NPM_PACKAGE {
        return None;
    }
    ClaudeCodeVersion::parse(package.get("version")?.as_str()?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;
    use crate::installer::paths::VERSION_MANAGERS;

    const fn v(major: u32, minor: u32, patch: u32) -> ClaudeCodeVersion {
        ClaudeCodeVersion::new(major, minor, patch)
    }

    fn process(kind: ClaudeKind, version: Option<ClaudeCodeVersion>) -> ClaudeProcess {
        ClaudeProcess {
            pid: 1,
            kind,
            version,
            started: None,
            terminal: false,
            at_prompt: false,
        }
    }

    /// A temporary home with no launcher in it.
    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::Builder::new().prefix("nkv").tempdir().unwrap();
        let paths = Paths::for_home(dir.path(), PathBuf::from("/x/nakama"));
        let installs = paths
            .claude_installs
            .iter()
            .map(|installs| &installs.folder);
        for launcher in paths
            .claude_launchers
            .iter()
            .chain([&paths.claude_native])
            .chain(installs)
        {
            assert!(launcher.starts_with(dir.path()), "{}", launcher.display());
        }
        (dir, paths)
    }

    /// Writes a file at `path`, creating its folders.
    fn file(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn link(from: &Path, to: &Path) {
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(to, from).unwrap();
    }

    /// The native installer's `~/.local/bin/claude`, at `version`.
    fn native(dir: &Path, version: &str) {
        let real = dir.join(".local/share/claude/versions").join(version);
        file(&real, "");
        link(&dir.join(".local/bin/claude"), &real);
    }

    /// An npm install of `version` under `prefix`, linked from `prefix/bin/claude` to `entry`
    /// (`cli.js`, or `bin/claude.exe` since 2.1.113).
    fn npm(prefix: &Path, version: &str, entry: &str) {
        let package = prefix.join("lib/node_modules/@anthropic-ai/claude-code");
        file(&package.join(entry), "");
        file(
            &package.join("package.json"),
            &format!(r#"{{ "name": "@anthropic-ai/claude-code", "version": "{version}" }}"#),
        );
        link(&prefix.join("bin/claude"), &package.join(entry));
    }

    fn terminal(paths: &Paths) -> Option<ClaudeCodeVersion> {
        ClaudeCodeVersions::detect(paths, &[])
            .terminal
            .map(|reader| reader.version)
    }

    #[test]
    fn the_native_installer_names_its_version_in_its_link() {
        let (dir, paths) = home();
        native(dir.path(), "2.1.332");
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(
            versions.terminal,
            Some(Reader {
                version: v(2, 1, 332),
                kind: ClaudeKind::Terminal,
                launcher: Some(dir.path().join(".local/bin/claude")),
            })
        );
        assert_eq!(versions.desktop, None);
        assert_eq!(versions.planned(), Some(v(2, 1, 332)));
    }

    #[test]
    fn an_npm_install_names_its_version_in_its_package() {
        for entry in ["cli.js", "bin/claude.exe"] {
            let (dir, paths) = home();
            npm(&dir.path().join("opt/homebrew"), "2.1.140", entry);
            assert_eq!(terminal(&paths), Some(v(2, 1, 140)), "{entry}");
        }
    }

    /// An install in `~/.claude/local` runs through a wrapper script beside its `node_modules`.
    #[test]
    fn a_local_install_names_its_version_beside_its_wrapper() {
        let (dir, paths) = home();
        let local = dir.path().join(".claude/local");
        file(
            &local.join("claude"),
            "#!/bin/sh\nexec node_modules/.bin/claude \"$@\"\n",
        );
        file(
            &local.join(NPM_PACKAGE_JSON),
            r#"{ "name": "@anthropic-ai/claude-code", "version": "2.1.150" }"#,
        );
        assert_eq!(terminal(&paths), Some(v(2, 1, 150)));
    }

    #[test]
    fn another_package_names_no_version() {
        let (dir, paths) = home();
        let package = dir.path().join("usr/local/lib/node_modules/other-claude");
        file(&package.join("bin/cli.js"), "");
        file(
            &package.join("package.json"),
            r#"{ "name": "other-claude", "version": "9.9.9" }"#,
        );
        link(
            &dir.path().join("usr/local/bin/claude"),
            &package.join("bin/cli.js"),
        );
        assert_eq!(terminal(&paths), None);
    }

    #[test]
    fn a_cask_names_its_version_in_its_folder() {
        let (dir, paths) = home();
        let real = dir
            .path()
            .join("opt/homebrew/Caskroom/claude-code/2.1.200/claude");
        file(&real, "");
        link(&dir.path().join("opt/homebrew/bin/claude"), &real);
        assert_eq!(terminal(&paths), Some(v(2, 1, 200)));
    }

    /// A version-like folder outside Claude Code's own layouts (a Node or tool manager's) is not
    /// Claude Code's version.
    #[test]
    fn a_version_like_folder_elsewhere_is_not_the_version() {
        for target in [
            ".asdf/installs/nodejs/22.1.0/bin/claude",
            ".local/share/mise/installs/claude/2025.1.6/bin/claude",
            "opt/homebrew/Cellar/claude/2.1.300/bin/claude",
        ] {
            let (dir, paths) = home();
            let real = dir.path().join(target);
            file(&real, "");
            link(&dir.path().join(".local/bin/claude"), &real);
            assert_eq!(terminal(&paths), None, "{target}");
        }
    }

    /// The native installer's `claude` decides when it exists, even next to newer installs and
    /// when it names no version (Q59).
    #[test]
    fn the_native_installer_decides_when_it_exists() {
        let (dir, paths) = home();
        npm(&dir.path().join("opt/homebrew"), "2.1.400", "cli.js");
        npm(
            &dir.path().join(".nvm/versions/node/v22.1.0"),
            "2.1.401",
            "cli.js",
        );
        native(dir.path(), "2.1.332");
        assert_eq!(terminal(&paths), Some(v(2, 1, 332)));

        fs::remove_file(dir.path().join(".local/bin/claude")).unwrap();
        file(&dir.path().join(".local/bin/claude"), "#!/bin/sh\n");
        assert_eq!(terminal(&paths), None);
    }

    /// Without the native installer, the newest install found decides, whatever its order: an
    /// install left behind stops updating, and does not hold the plan back (Q59).
    #[test]
    fn without_the_native_installer_the_newest_install_decides() {
        let (dir, paths) = home();
        npm(&dir.path().join("opt/homebrew"), "2.0.30", "cli.js");
        npm(&dir.path().join("usr/local"), "2.1.100", "cli.js");
        assert_eq!(terminal(&paths), Some(v(2, 1, 100)));

        // A launcher that names no version is passed over for one that does.
        let local = dir.path().join(".claude/local/claude");
        file(&local, "#!/bin/sh\n");
        assert_eq!(terminal(&paths), Some(v(2, 1, 100)));

        // Equal versions: the earlier in order is named.
        npm(
            &dir.path().join(".nvm/versions/node/v22.1.0"),
            "2.1.100",
            "cli.js",
        );
        let reader = installed(&paths).unwrap();
        assert_eq!(
            reader.launcher.unwrap(),
            dir.path().join(".nvm/versions/node/v22.1.0/bin/claude")
        );

        // A stale copy counts once it runs.
        let stale = process(ClaudeKind::Terminal, Some(v(2, 0, 30)));
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[stale])
                .terminal
                .unwrap()
                .version,
            v(2, 0, 30)
        );
    }

    /// The case a Finder-launched app got wrong: no native installer, the real install under a
    /// version manager, and a stale Homebrew npm install at a supported version. The version
    /// manager's newer install decides, and is named.
    #[test]
    fn a_stale_homebrew_install_does_not_win_over_a_version_manager() {
        for (folder, entry) in [
            (".nvm/versions/node/v22.11.0", "cli.js"),
            (".local/share/mise/installs/node/22.11.0", "bin/claude.exe"),
        ] {
            let (dir, paths) = home();
            npm(&dir.path().join("opt/homebrew"), "2.1.110", "cli.js");
            npm(&dir.path().join(folder), "2.1.330", entry);
            let reader = installed(&paths).unwrap();
            assert_eq!(reader.version, v(2, 1, 330), "{folder}");
            assert_eq!(
                reader.launcher.unwrap(),
                dir.path().join(folder).join("bin/claude")
            );
            let versions = ClaudeCodeVersions::detect(&paths, &[]);
            assert_eq!(versions.planned(), Some(v(2, 1, 330)), "{folder}");
        }
        // The other way round, a current Homebrew cask beats a stale version manager's copy.
        let (dir, paths) = home();
        let cask = dir
            .path()
            .join("opt/homebrew/Caskroom/claude-code/2.1.330/claude");
        file(&cask, "");
        link(&dir.path().join("opt/homebrew/bin/claude"), &cask);
        npm(
            &dir.path().join(".nvm/versions/node/v18.20.0"),
            "2.1.110",
            "cli.js",
        );
        assert_eq!(terminal(&paths), Some(v(2, 1, 330)));
    }

    /// Every version manager's layout is read, and among one manager's installs the newest
    /// counts.
    #[test]
    fn each_version_managers_installs_are_read() {
        for &(folder, launcher) in &VERSION_MANAGERS {
            let (dir, paths) = home();
            let prefix = launcher.strip_suffix("bin/claude").unwrap();
            for (install, version) in [("a-older", "2.1.120"), ("b-newer", "2.1.320")] {
                let root = dir.path().join(folder).join(install).join(prefix);
                npm(&root, version, "cli.js");
            }
            assert_eq!(terminal(&paths), Some(v(2, 1, 320)), "{folder}");
        }
    }

    /// The cap counts only installs that have `claude`: one install with it among a thousand
    /// without is still found, wherever the listing puts it.
    #[test]
    fn the_install_cap_counts_only_installs_with_claude() {
        let (dir, paths) = home();
        let node = dir.path().join(".nvm/versions/node");
        for n in 0..(MAX_INSTALLS * 16) {
            fs::create_dir_all(node.join(format!("v{n}.0.0/bin"))).unwrap();
        }
        npm(&node.join("v99999.0.0"), "2.1.300", "cli.js");
        assert_eq!(terminal(&paths), Some(v(2, 1, 300)));
    }

    /// Without the native installer, the oldest install found is kept for the hooks' form (Q59),
    /// and only when it is older than the newest.
    #[test]
    fn the_oldest_install_is_kept_for_the_form() {
        let (dir, paths) = home();
        npm(&dir.path().join("opt/homebrew"), "2.1.110", "cli.js");
        npm(
            &dir.path().join(".nvm/versions/node/v22.1.0"),
            "2.1.330",
            "cli.js",
        );
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions.planned(), Some(v(2, 1, 330)));
        assert_eq!(
            versions.oldest_install.as_ref().unwrap().version,
            v(2, 1, 110)
        );
        assert_eq!(versions.planned_form(), Some(v(2, 1, 110)));

        // One install: nothing older to keep.
        let (dir, paths) = home();
        npm(
            &dir.path().join(".nvm/versions/node/v22.1.0"),
            "2.1.330",
            "cli.js",
        );
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions.oldest_install, None);
        assert_eq!(versions.planned_form(), Some(v(2, 1, 330)));

        // The native installer decides alone, for the form too.
        let (dir, paths) = home();
        npm(
            &dir.path().join(".nvm/versions/node/v18.1.0"),
            "2.1.110",
            "cli.js",
        );
        native(dir.path(), "2.1.332");
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions.planned_form(), Some(v(2, 1, 332)));

        // An install too old to support makes the form a shell command line, not the plan
        // unknown.
        let (dir, paths) = home();
        npm(&dir.path().join("usr/local"), "2.0.30", "cli.js");
        npm(
            &dir.path().join(".nvm/versions/node/v22.1.0"),
            "2.1.330",
            "cli.js",
        );
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions.planned(), Some(v(2, 1, 330)));
        assert_eq!(versions.planned_form(), Some(v(2, 0, 30)));
    }

    /// Only one level of each version manager's folder is read, and its shims are not followed.
    #[test]
    fn version_managers_are_read_one_level_deep() {
        let (dir, paths) = home();
        // Deeper than the layout: not found.
        npm(
            &dir.path().join(".nvm/versions/node/nested/v22.1.0"),
            "2.1.300",
            "cli.js",
        );
        // A shim leads to the version manager, not to Claude Code.
        let volta = dir.path().join(".volta/bin/volta-shim");
        file(&volta, "");
        link(&dir.path().join(".volta/bin/claude"), &volta);
        assert_eq!(terminal(&paths), None);

        // Many installs stay bounded and still answer.
        for n in 0..(MAX_INSTALLS + 8) {
            fs::create_dir_all(dir.path().join(format!(".nvm/versions/node/v{n}.0.0"))).unwrap();
        }
        assert_eq!(terminal(&paths), None);
    }

    #[test]
    fn no_launcher_and_no_agent_is_unknown() {
        let (dir, paths) = home();
        link(
            &dir.path().join(".local/bin/claude"),
            &dir.path().join("gone"),
        );
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions, ClaudeCodeVersions::default());
        assert_eq!(versions.planned(), None);
        assert_eq!(versions.unsupported(), None);
    }

    /// A reader older than Nakama supports makes the version unknown, and is named.
    #[test]
    fn a_reader_too_old_makes_the_version_unknown() {
        for (version, supported) in [
            ("0.2.0", false),
            ("1.0.38", false),
            ("2.1.100", false),
            ("2.1.101", true),
            ("2.1.332", true),
        ] {
            let (dir, paths) = home();
            native(dir.path(), version);
            let versions = ClaudeCodeVersions::detect(&paths, &[]);
            assert_eq!(versions.planned().is_some(), supported, "{version}");
            assert_eq!(versions.unsupported().is_some(), !supported, "{version}");
        }
        // Desktop too old, terminal fine: the plan is unknown, and Desktop is named.
        let (dir, paths) = home();
        native(dir.path(), "2.1.332");
        let old = process(ClaudeKind::Desktop, Some(v(2, 0, 1)));
        let versions = ClaudeCodeVersions::detect(&paths, &[old]);
        assert_eq!(versions.planned(), None);
        assert_eq!(versions.unsupported().unwrap().kind, ClaudeKind::Desktop);
    }

    /// Q45: one plan for both, so the older one decides; Desktop unknown falls back to the
    /// terminal's, and the terminal unknown to Desktop's.
    #[test]
    fn the_oldest_reader_decides() {
        let (dir, paths) = home();
        native(dir.path(), "2.1.332");
        let desktop = process(ClaudeKind::Desktop, Some(v(2, 1, 331)));
        let versions = ClaudeCodeVersions::detect(&paths, &[desktop]);
        assert_eq!(versions.desktop.as_ref().unwrap().version, v(2, 1, 331));
        assert_eq!(versions.planned(), Some(v(2, 1, 331)));
        assert_eq!(versions.oldest().unwrap().kind, ClaudeKind::Desktop);
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[]).planned(),
            Some(v(2, 1, 332))
        );
        let (_empty, nothing) = home();
        assert_eq!(
            ClaudeCodeVersions::detect(&nothing, &[desktop]).planned(),
            Some(v(2, 1, 331))
        );
        // A terminal agent still running an older version reads the file too.
        let old = process(ClaudeKind::Terminal, Some(v(2, 1, 300)));
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[desktop, old]).planned(),
            Some(v(2, 1, 300))
        );
        // An agent whose version is unknown changes nothing.
        let unknown = process(ClaudeKind::Desktop, None);
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[unknown]).planned(),
            Some(v(2, 1, 332))
        );
    }

    #[test]
    fn shells_are_known_by_name() {
        for name in ["zsh", "-zsh", "bash", "-bash", "fish", "sh", "nu"] {
            assert!(is_shell(name), "{name}");
        }
        for name in [
            "node",
            "Code Helper",
            "claude",
            "tmux",
            "launchd",
            "zshell",
            "",
        ] {
            assert!(!is_shell(name), "{name}");
        }
    }

    #[test]
    fn executables_are_classified_by_layout() {
        let cases = [
            (
                "/Users/u/Library/Application Support/Claude/claude-code/2.1.331/5cdc5c10ac5c/claude.app/Contents/MacOS/claude",
                Some((ClaudeKind::Desktop, Some(v(2, 1, 331)))),
            ),
            (
                "/Users/u/Library/Application Support/Claude/claude-code/next/claude",
                Some((ClaudeKind::Desktop, None)),
            ),
            (
                "/Users/u/.local/share/claude/versions/2.1.332",
                Some((ClaudeKind::Terminal, Some(v(2, 1, 332)))),
            ),
            (
                "/opt/homebrew/Caskroom/claude-code/2.1.200/claude",
                Some((ClaudeKind::Terminal, Some(v(2, 1, 200)))),
            ),
            ("/usr/local/bin/claude", Some((ClaudeKind::Terminal, None))),
            (
                "/Users/u/.asdf/installs/nodejs/22.1.0/lib/node_modules/@anthropic-ai/claude-code/bin/claude.exe",
                Some((ClaudeKind::Terminal, None)),
            ),
            (
                "/Users/u/.local/share/mise/installs/claude/2025.1.6/bin/claude",
                Some((ClaudeKind::Terminal, None)),
            ),
            ("/opt/homebrew/bin/node", None),
            ("/Applications/Claude.app/Contents/MacOS/Claude", None),
            ("/usr/local/bin/claude-helper", None),
            (
                "/Users/u/.local/share/claude/versions/latest",
                Some((ClaudeKind::Terminal, None)),
            ),
        ];
        for (exe, want) in cases {
            assert_eq!(classify(exe), want, "{exe}");
        }
    }

    /// A process counts as started at a prompt when a shell with job control (a prompt's) runs
    /// it as a job of its own, and not when a script runs it: it then joins the script's process
    /// group. `set -m` gives the shell job control without a terminal.
    #[test]
    fn a_shell_job_is_at_a_prompt_and_a_scripts_child_is_not() {
        use std::os::unix::process::CommandExt;

        for (script, at_prompt) in [
            ("set -m; /bin/sleep 30; :", true),
            ("/bin/sleep 30; :", false),
        ] {
            let mut shell = std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .process_group(0)
                .stdin(std::process::Stdio::null())
                .spawn()
                .unwrap();
            // The shell's child once it runs `sleep`: the shell sets the job's process group
            // between its fork and `exec`, so a read before then could see neither.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let child = loop {
                let child = nakama_proc::pids().into_iter().find(|&pid| {
                    nakama_proc::short_info(pid).is_some_and(|info| info.parent == shell.id())
                        && nakama_proc::path(pid).as_deref() == Some("/bin/sleep")
                });
                if child.is_some() || std::time::Instant::now() >= deadline {
                    break child;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            let info = child.and_then(nakama_proc::info);
            let judged = info.as_ref().map(started_at_prompt);
            // Only the processes this test started: the shell's group, and the job's.
            for group in [Some(shell.id()), child].into_iter().flatten() {
                let _ = std::process::Command::new("/bin/kill")
                    .args(["-KILL", "--", &format!("-{group}")])
                    .stderr(std::process::Stdio::null())
                    .status();
            }
            let _ = shell.wait();
            let info = info.unwrap_or_else(|| panic!("the shell's child: {script}"));
            assert_eq!(info.group_leader, at_prompt, "{script}");
            assert_eq!(judged, Some(at_prompt), "{script}");
        }
    }

    /// The scan finds a running native `claude` of this user, with its version, start time and
    /// terminal, and none of another user's.
    #[test]
    fn the_scan_finds_this_users_claude() {
        let dir = tempfile::Builder::new().prefix("nkv").tempdir().unwrap();
        let exe = dir.path().join(".local/share/claude/versions/2.1.300");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::copy("/bin/sleep", &exe).unwrap();
        let mut child = std::process::Command::new(&exe).arg("30").spawn().unwrap();
        let found = (0..200).find_map(|_| {
            let me = rustix::process::geteuid().as_raw();
            let found = running_as(me).into_iter().find(|p| p.pid == child.id());
            if found.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            found
        });
        let other = running_as(rustix::process::geteuid().as_raw() + 1);
        let _ = child.kill();
        let _ = child.wait();
        let found = found.expect("the scan lists the running claude");
        assert_eq!(found.kind, ClaudeKind::Terminal);
        assert_eq!(found.version, Some(v(2, 1, 300)));
        assert!(found.started.is_some());
        assert_eq!(found.terminal, std::fs::File::open("/dev/tty").is_ok());
        // Started by this test, not by a shell.
        assert!(!found.at_prompt);
        assert!(other.iter().all(|p| p.pid != child.id()), "another user's");
    }
}
