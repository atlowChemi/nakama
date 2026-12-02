//! Where the installer reads and writes. Every path is a field, so tests point all of them at a
//! temporary directory and never touch the real `~/.claude` or `~/.nakama`.

use std::path::{Path, PathBuf};

use crate::store::DATA_DIR;

/// The end of the guard script's path, `~/.nakama/bin/nakama-hook`. A hook handler is Nakama's when
/// its command ends in this (INS-P1 tagging), so an entry left by an old home or app path is still
/// found and repaired.
pub const GUARD_TAIL: &str = "/.nakama/bin/nakama-hook";

/// The paths one installer run uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Claude Code's config directory: `~/.claude`, or `CLAUDE_CONFIG_DIR` when that is set, as
    /// Claude Code resolves it (INS-P1).
    pub claude_config_dir: PathBuf,
    /// The directory other tools reference (spec question Q6): `~/.nakama`. The guard script is
    /// `bin/nakama-hook` in it; it must end in `.nakama` for the tags to find Nakama's entries.
    pub nakama_dir: PathBuf,
    /// Nakama's support directory (Q6). Install markers live in `installer/` in it.
    pub support_dir: PathBuf,
    /// The helper binary the guard script runs, inside the app bundle
    /// (`/Applications/Nakama.app/Contents/MacOS/nakama`).
    pub helper: PathBuf,
    /// Claude Code's managed settings directory, `/Library/Application Support/ClaudeCode`
    /// (`managed-settings.json` and `managed-settings.d/`). Read only ([`managed`]).
    ///
    /// [`managed`]: super::managed
    pub managed_dir: PathBuf,
    /// The `com.anthropic.claudecode` managed preferences plists, the per-user one first
    /// (`/Library/Managed Preferences/<user>/`, then the device-wide one). Claude Code's docs name
    /// only the domain; these are where macOS keeps managed preferences. Read only.
    pub managed_preferences: Vec<PathBuf>,
    /// The native installer's `claude`, `~/.local/bin/claude`. When it exists, it is the `claude`
    /// the user runs, and only its version is read (spec question Q57, [`claude_versions`]).
    ///
    /// [`claude_versions`]: super::claude_versions
    pub claude_native: PathBuf,
    /// The other places the terminal's `claude` may be installed, in the order a shell finds them:
    /// `claude` in each `PATH` folder, an install in Claude Code's config directory
    /// (`local/claude`), then Homebrew's and `/usr/local`'s `bin/claude`.
    pub claude_launchers: Vec<PathBuf>,
    /// Where version managers keep installs that may hold `claude` ([`VERSION_MANAGERS`]), inside
    /// the home folder. Their folders are on a shell's `PATH` only, which an app started from the
    /// Finder or at login does not have (Q57).
    pub claude_installs: Vec<Installs>,
}

/// Where one version manager keeps its installs: a folder per version (or per package) in
/// `folder`, with `claude` at `launcher` inside each one that has Claude Code installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installs {
    pub folder: PathBuf,
    pub launcher: &'static str,
}

/// The version managers' install folders, relative to the home folder, and where `claude` is
/// inside each install (Q57). Each is read one level deep: the install folders in it, then one
/// path in each. Their shims (`~/.volta/bin`, mise's and asdf's `shims`) lead to the version
/// manager, not to Claude Code, so the installs behind them are read instead.
pub const VERSION_MANAGERS: [(&str, &str); 8] = [
    // nvm: one Node per version, with npm's global packages in it.
    (".nvm/versions/node", "bin/claude"),
    // fnm: its macOS default, its XDG location, and its older one.
    (
        "Library/Application Support/fnm/node-versions",
        "installation/bin/claude",
    ),
    (".local/share/fnm/node-versions", "installation/bin/claude"),
    (".fnm/node-versions", "installation/bin/claude"),
    // mise: a Node's global packages, and `npm:@anthropic-ai/claude-code` as a tool of its own.
    (".local/share/mise/installs/node", "bin/claude"),
    (
        ".local/share/mise/installs/npm-anthropic-ai-claude-code",
        "bin/claude",
    ),
    // asdf: a Node's global packages.
    (".asdf/installs/nodejs", "bin/claude"),
    // Volta: one folder per installed package, under its scope.
    (".volta/tools/image/packages/@anthropic-ai", "bin/claude"),
];

/// Claude Code's managed settings directory on macOS.
pub const MANAGED_DIR: &str = "/Library/Application Support/ClaudeCode";

/// Where macOS keeps managed preferences.
pub const MANAGED_PREFERENCES_DIR: &str = "/Library/Managed Preferences";

/// The current user's short name, from the system (`id -un`), not from `$USER`, which any parent
/// process may set. `None` when it cannot be read.
fn user_name() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8(output.stdout).ok()?;
    let name = name.trim();
    (output.status.success() && !name.is_empty() && !name.contains('/')).then(|| name.to_owned())
}

/// Where Homebrew and other package managers put `claude`, outside the home directory.
pub const SYSTEM_LAUNCHERS: [&str; 2] = ["/opt/homebrew/bin/claude", "/usr/local/bin/claude"];

/// The native installer's launcher inside `home`.
fn native_launcher(home: &Path) -> PathBuf {
    home.join(".local/bin/claude")
}

/// An install's wrapper script in Claude Code's config directory `config`.
fn local_launcher(config: &Path) -> PathBuf {
    config.join("local/claude")
}

/// The version managers' install folders inside `home` ([`VERSION_MANAGERS`]).
fn version_manager_installs(home: &Path) -> Vec<Installs> {
    VERSION_MANAGERS
        .iter()
        .map(|&(folder, launcher)| Installs {
            folder: home.join(folder),
            launcher,
        })
        .collect()
}

/// The managed preferences domain Claude Code reads, as a plist file name.
pub const MANAGED_PREFERENCES_FILE: &str = "com.anthropic.claudecode.plist";

impl Paths {
    /// The default layout under `home`: `~/.claude`, `~/.nakama` and the support directory.
    ///
    /// The system-wide managed settings are taken inside `home` too, at the paths they have under
    /// `/` (`<home>/Library/Application Support/ClaudeCode`, `<home>/Library/Managed
    /// Preferences/…`), so a test home or `NAKAMA_INSTALLER_HOME` never reads the real ones.
    /// [`from_env`](Self::from_env) points them at the system.
    #[must_use]
    pub fn for_home(home: &Path, helper: PathBuf) -> Self {
        let system = |path: &str| home.join(path.trim_start_matches('/'));
        let claude_config_dir = home.join(".claude");
        let claude_launchers = [local_launcher(&claude_config_dir)]
            .into_iter()
            .chain(SYSTEM_LAUNCHERS.map(system))
            .collect();
        Self {
            claude_config_dir,
            nakama_dir: home.join(".nakama"),
            support_dir: home.join(DATA_DIR),
            helper,
            managed_dir: system(MANAGED_DIR),
            managed_preferences: vec![
                system(MANAGED_PREFERENCES_DIR).join(MANAGED_PREFERENCES_FILE),
            ],
            claude_native: native_launcher(home),
            claude_launchers,
            claude_installs: version_manager_installs(home),
        }
    }

    /// The real layout: the user's home, with `CLAUDE_CONFIG_DIR` honoured as Claude Code honours
    /// it, and the system's managed settings. `None` when the home directory is unknown.
    #[must_use]
    pub fn from_env(helper: PathBuf) -> Option<Self> {
        let home = std::env::home_dir()?;
        let mut paths = Self::for_home(&home, helper);
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
            paths.claude_config_dir = PathBuf::from(dir);
        }
        // `PATH` order, the `claude` a shell would run, when the app has a shell's `PATH`.
        let on_path = std::env::var_os("PATH")
            .map(|path| {
                std::env::split_paths(&path)
                    .filter(|dir| dir.is_absolute())
                    .map(|dir| dir.join("claude"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut launchers = Vec::new();
        for launcher in on_path
            .into_iter()
            .chain([local_launcher(&paths.claude_config_dir)])
            .chain(SYSTEM_LAUNCHERS.map(PathBuf::from))
        {
            if launcher != paths.claude_native && !launchers.contains(&launcher) {
                launchers.push(launcher);
            }
        }
        paths.claude_launchers = launchers;
        paths.managed_dir = PathBuf::from(MANAGED_DIR);
        let preferences = Path::new(MANAGED_PREFERENCES_DIR);
        paths.managed_preferences = user_name()
            .map(|user| preferences.join(user).join(MANAGED_PREFERENCES_FILE))
            .into_iter()
            .chain([preferences.join(MANAGED_PREFERENCES_FILE)])
            .collect();
        Some(paths)
    }

    /// The guard script, `~/.nakama/bin/nakama-hook`.
    #[must_use]
    pub fn guard(&self) -> PathBuf {
        self.nakama_dir.join("bin").join("nakama-hook")
    }

    /// Claude Code's user settings, `~/.claude/settings.json`.
    #[must_use]
    pub fn claude_settings(&self) -> PathBuf {
        self.claude_config_dir.join("settings.json")
    }

    /// Where install markers are stored: `installer/` in the support directory.
    #[must_use]
    pub fn markers_dir(&self) -> PathBuf {
        self.support_dir.join("installer")
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{MANAGED_PREFERENCES_FILE, Paths, user_name};

    #[test]
    fn the_user_name_comes_from_the_system() {
        let name = user_name().expect("id -un answers");
        assert!(!name.is_empty() && !name.contains('/'));
    }

    /// A test home never points at the system's managed settings.
    #[test]
    fn a_home_keeps_the_managed_settings_inside_it() {
        let home = Path::new("/tmp/nakama-test-home");
        let paths = Paths::for_home(home, PathBuf::from("/x/nakama"));
        assert!(paths.managed_dir.starts_with(home));
        assert_eq!(
            paths.managed_preferences,
            [home
                .join("Library/Managed Preferences")
                .join(MANAGED_PREFERENCES_FILE)]
        );
    }
}
