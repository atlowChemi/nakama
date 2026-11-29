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
}

impl Paths {
    /// The default layout under `home`: `~/.claude`, `~/.nakama` and the support directory.
    #[must_use]
    pub fn for_home(home: &Path, helper: PathBuf) -> Self {
        Self {
            claude_config_dir: home.join(".claude"),
            nakama_dir: home.join(".nakama"),
            support_dir: home.join(DATA_DIR),
            helper,
        }
    }

    /// The real layout: the user's home, with `CLAUDE_CONFIG_DIR` honoured as Claude Code honours
    /// it. `None` when the home directory is unknown.
    #[must_use]
    pub fn from_env(helper: PathBuf) -> Option<Self> {
        let mut paths = Self::for_home(&std::env::home_dir()?, helper);
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
            paths.claude_config_dir = PathBuf::from(dir);
        }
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
