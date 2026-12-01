//! Which Claude Code versions read `~/.claude/settings.json` (INS-8, spec question Q45).
//!
//! Two copies of Claude Code read the same file and update on their own schedules: the terminal's
//! `claude`, and the copy Claude Desktop bundles. One hook plan serves both, so it is made for the
//! older of the two ([`ClaudeCodeVersions::oldest`]). Nothing here starts a process:
//!
//! - **The terminal's version** comes from where its launcher leads ([`Paths::claude_launchers`]):
//!   the native installer's `~/.local/bin/claude` is a link to `…/claude/versions/<version>`, a
//!   Homebrew cask keeps `Caskroom/claude-code/<version>/`, and an npm install's `cli.js` sits
//!   beside a `package.json` that names its version. Several installs: the oldest.
//! - **Running agents** ([`running`]) add theirs, from the process table: each process's
//!   executable path, never its arguments, environment or files. A terminal agent still running an
//!   older version reads the file too. Claude Desktop's agents run from
//!   [`DESKTOP_AGENT_DIR`]`<version>/`, which is the only place Desktop's version shows (Q45).
//!
//! When Desktop runs no agent, its version is unknown and the plan follows the terminal's alone
//! (Q45's fallback). When neither is known the version is unknown, and the hooks target changes
//! nothing installed (PRD 05 FR-11a).

use std::path::{Component, Path};

use serde::Serialize;

use crate::installer::paths::Paths;
use crate::installer::targets::claude_hooks::ClaudeCodeVersion;
use crate::launcher::DESKTOP_AGENT_DIR;

/// The npm package Claude Code ships as.
const NPM_PACKAGE: &str = "@anthropic-ai/claude-code";

/// How many folders above an npm install's `cli.js` its `package.json` may be.
const PACKAGE_DEPTH: usize = 3;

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
    /// Its version, when its executable path names one.
    pub version: Option<ClaudeCodeVersion>,
}

/// The Claude Code versions that read `settings.json`; `None` where unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeVersions {
    /// The terminal's: the oldest installed or running.
    pub terminal: Option<ClaudeCodeVersion>,
    /// Claude Desktop's bundled one: the oldest of its running agents.
    pub desktop: Option<ClaudeCodeVersion>,
}

impl ClaudeCodeVersions {
    /// The version the hook plan must hold for: the older of the two known ones (Q45). `None`
    /// when neither is known.
    #[must_use]
    pub fn oldest(&self) -> Option<ClaudeCodeVersion> {
        match (self.terminal, self.desktop) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The versions from the installed launchers in `paths` and the running `processes`.
    #[must_use]
    pub fn detect(paths: &Paths, processes: &[ClaudeProcess]) -> Self {
        let installed = paths
            .claude_launchers
            .iter()
            .filter_map(|launcher| installed_version(launcher));
        let running = |kind| {
            processes
                .iter()
                .filter(move |p| p.kind == kind)
                .filter_map(|p| p.version)
        };
        Self {
            terminal: installed.chain(running(ClaudeKind::Terminal)).min(),
            desktop: running(ClaudeKind::Desktop).min(),
        }
    }
}

/// The version a path names: its last component that is a version (`…/versions/2.1.332`,
/// `…/claude-code/2.1.331/claude.app/…`, `…/Caskroom/claude-code/2.1.332/claude`).
fn version_in_path(path: &str) -> Option<ClaudeCodeVersion> {
    Path::new(path)
        .components()
        .rev()
        .filter_map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .find_map(ClaudeCodeVersion::parse)
}

/// Whether `exe`, a process's executable path, is Claude Code, and which: Desktop's bundled copy
/// (under [`DESKTOP_AGENT_DIR`]), the native installer's (`…/claude/versions/<version>`), or any
/// executable named `claude`. An npm install runs as `node`, which this cannot tell apart.
#[must_use]
pub fn classify(exe: &str) -> Option<(ClaudeKind, Option<ClaudeCodeVersion>)> {
    if let Some((_, rest)) = exe.split_once(DESKTOP_AGENT_DIR) {
        let version = rest.split('/').next().and_then(ClaudeCodeVersion::parse);
        return Some((ClaudeKind::Desktop, version));
    }
    let path = Path::new(exe);
    let name = path.file_name()?.to_str()?;
    let native = path
        .parent()
        .is_some_and(|dir| dir.ends_with("claude/versions"));
    if native {
        return Some((ClaudeKind::Terminal, ClaudeCodeVersion::parse(name)));
    }
    (name == "claude").then(|| (ClaudeKind::Terminal, version_in_path(exe)))
}

/// The Claude Code processes running as this user, from the process table. Reads each process's
/// executable path and owner only. A few hundred system calls, no process started.
#[must_use]
pub fn running() -> Vec<ClaudeProcess> {
    let me = rustix::process::geteuid().as_raw();
    nakama_proc::pids()
        .into_iter()
        .filter(|&pid| nakama_proc::short_info(pid).is_some_and(|info| info.uid == me))
        .filter_map(|pid| {
            let (kind, version) = classify(&nakama_proc::path(pid)?)?;
            Some(ClaudeProcess { pid, kind, version })
        })
        .collect()
}

/// The version an installed launcher leads to, without running it: `None` if it is missing or
/// names none. Follows links to the real file, then reads the version from its path, or from the
/// npm package's `package.json` beside an npm install's `cli.js`.
#[must_use]
pub fn installed_version(launcher: &Path) -> Option<ClaudeCodeVersion> {
    let real = std::fs::canonicalize(launcher).ok()?;
    if let Some(version) = real.to_str().and_then(version_in_path) {
        return Some(version);
    }
    real.ancestors()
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

    const fn v(major: u32, minor: u32, patch: u32) -> ClaudeCodeVersion {
        ClaudeCodeVersion::new(major, minor, patch)
    }

    fn process(kind: ClaudeKind, version: Option<ClaudeCodeVersion>) -> ClaudeProcess {
        ClaudeProcess {
            pid: 1,
            kind,
            version,
        }
    }

    /// A temporary home with no launcher in it.
    fn home() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::Builder::new().prefix("nkv").tempdir().unwrap();
        let paths = Paths::for_home(dir.path(), PathBuf::from("/x/nakama"));
        for launcher in &paths.claude_launchers {
            assert!(launcher.starts_with(dir.path()), "{}", launcher.display());
        }
        (dir, paths)
    }

    /// Writes an executable file at `path`, creating its folders.
    fn file(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn link(from: &Path, to: &Path) {
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(to, from).unwrap();
    }

    #[test]
    fn the_native_installer_names_its_version_in_its_link() {
        let (dir, paths) = home();
        let real = dir.path().join(".local/share/claude/versions/2.1.332");
        file(&real, "");
        link(&dir.path().join(".local/bin/claude"), &real);
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[]),
            ClaudeCodeVersions {
                terminal: Some(v(2, 1, 332)),
                desktop: None,
            }
        );
    }

    #[test]
    fn an_npm_install_names_its_version_in_its_package() {
        let (dir, paths) = home();
        let package = dir
            .path()
            .join("opt/homebrew/lib/node_modules/@anthropic-ai/claude-code");
        file(&package.join("cli.js"), "");
        file(
            &package.join("package.json"),
            r#"{ "name": "@anthropic-ai/claude-code", "version": "2.1.140" }"#,
        );
        link(
            &dir.path().join("opt/homebrew/bin/claude"),
            &package.join("cli.js"),
        );
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[]).terminal,
            Some(v(2, 1, 140))
        );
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
        assert_eq!(ClaudeCodeVersions::detect(&paths, &[]).terminal, None);
    }

    #[test]
    fn a_cask_names_its_version_in_its_folder() {
        let (dir, paths) = home();
        let real = dir
            .path()
            .join("opt/homebrew/Caskroom/claude-code/2.1.200/claude");
        file(&real, "");
        link(&dir.path().join("opt/homebrew/bin/claude"), &real);
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[]).terminal,
            Some(v(2, 1, 200))
        );
    }

    #[test]
    fn no_launcher_and_no_agent_is_unknown() {
        let (dir, paths) = home();
        // A launcher that leads nowhere, and one that names no version.
        link(
            &dir.path().join(".local/bin/claude"),
            &dir.path().join("gone"),
        );
        file(&dir.path().join("usr/local/bin/claude"), "#!/bin/sh\n");
        let versions = ClaudeCodeVersions::detect(&paths, &[]);
        assert_eq!(versions, ClaudeCodeVersions::default());
        assert_eq!(versions.oldest(), None);
    }

    /// Q45: one plan for both, so the older one decides; Desktop unknown falls back to the
    /// terminal's, and the terminal unknown to Desktop's.
    #[test]
    fn the_oldest_reader_decides() {
        let (dir, paths) = home();
        let real = dir.path().join(".local/share/claude/versions/2.1.332");
        file(&real, "");
        link(&dir.path().join(".local/bin/claude"), &real);
        let desktop = process(ClaudeKind::Desktop, Some(v(2, 1, 331)));
        let versions = ClaudeCodeVersions::detect(&paths, &[desktop]);
        assert_eq!(versions.desktop, Some(v(2, 1, 331)));
        assert_eq!(versions.oldest(), Some(v(2, 1, 331)));
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[]).oldest(),
            Some(v(2, 1, 332))
        );
        let (_empty, nothing) = home();
        assert_eq!(
            ClaudeCodeVersions::detect(&nothing, &[desktop]).oldest(),
            Some(v(2, 1, 331))
        );
        // A terminal agent still running an older version reads the file too.
        let old = process(ClaudeKind::Terminal, Some(v(2, 1, 300)));
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[desktop, old]).oldest(),
            Some(v(2, 1, 300))
        );
        // An agent whose version is unknown changes nothing.
        let unknown = process(ClaudeKind::Desktop, None);
        assert_eq!(
            ClaudeCodeVersions::detect(&paths, &[unknown]),
            ClaudeCodeVersions {
                terminal: Some(v(2, 1, 332)),
                desktop: None,
            }
        );
    }

    #[test]
    fn executables_are_classified_by_path() {
        let cases = [
            (
                "/Users/u/Library/Application Support/Claude/claude-code/2.1.331/claude.app/Contents/MacOS/claude",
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
            ("/opt/homebrew/bin/node", None),
            ("/Applications/Claude.app/Contents/MacOS/Claude", None),
            ("/usr/local/bin/claude-helper", None),
        ];
        for (exe, want) in cases {
            assert_eq!(classify(exe), want, "{exe}");
        }
    }

    /// The scan reads the real process table; it starts nothing and finds no test process.
    #[test]
    fn the_scan_finds_no_test_process() {
        let me = std::process::id();
        assert!(running().iter().all(|p| p.pid != me));
    }
}
