//! Tests for the installer framework, the guard script and the Claude Code hooks target (INS-2).
//!
//! Every test runs in its own temporary home ([`Home`]): Claude Code's config directory, `~/.nakama`
//! and the support directory are all inside it, so no test reads or writes the real `~/.claude*`
//! or `~/.nakama`. Inputs are the INS-P1 corpus in `json_edit/fixtures/`.

mod connect;
mod guard_script;
mod managed;
#[cfg(debug_assertions)]
mod probe_hooks;
mod repair;
mod reporting;
mod review;
mod safety;
mod versions;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::{Action, ClaudeCodeVersion, Integration, Paths, Plan};

/// A temporary home with Nakama's paths inside it.
struct Home {
    dir: TempDir,
    paths: Paths,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new().prefix("nki").tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(home.join(".claude")).unwrap();
        let helper = dir.path().join("Nakama.app/Contents/MacOS/nakama");
        let paths = Paths::for_home(&home, helper);
        let this = Self { dir, paths };
        this.assert_isolated();
        this
    }

    /// Every path the installer may touch is inside the temporary directory.
    fn assert_isolated(&self) {
        let root = self.dir.path();
        for path in [
            &self.paths.claude_config_dir,
            &self.paths.nakama_dir,
            &self.paths.support_dir,
            &self.paths.helper,
            &self.paths.managed_dir,
            &self.paths.claude_native,
        ]
        .into_iter()
        .chain(&self.paths.managed_preferences)
        .chain(&self.paths.claude_launchers)
        .chain(
            self.paths
                .claude_installs
                .iter()
                .map(|installs| &installs.folder),
        ) {
            assert!(
                path.starts_with(root),
                "{} escapes the test home",
                path.display()
            );
        }
    }

    fn settings(&self) -> PathBuf {
        self.paths.claude_settings()
    }

    fn write_settings(&self, text: &str) {
        fs::write(self.settings(), text).unwrap();
    }

    fn read_settings(&self) -> String {
        fs::read_to_string(self.settings()).unwrap()
    }

    fn claude_code(&self) -> Integration {
        Integration::claude_code(&self.paths, None)
    }

    /// Claude Code with the probe's extra hooks (HKH-P1b), as a development build started with
    /// `NAKAMA_PROBE_EXTRA_HOOKS=1` plans it.
    #[cfg(debug_assertions)]
    fn claude_code_probe(&self) -> Integration {
        Integration::claude_code_with_probe_hooks(
            &self.paths,
            &super::ClaudeCodeVersions::default(),
            true,
        )
    }

    fn claude_code_at(&self, version: ClaudeCodeVersion) -> Integration {
        Integration::claude_code(&self.paths, Some(version))
    }
}

/// Plans `action` and applies it.
fn run(integration: &Integration, action: Action) -> Plan {
    let plan = integration.plan(action).unwrap();
    integration.apply(&plan).unwrap();
    plan
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// Every `*.json` fixture in `json_edit/fixtures/<dir>`, by file name.
fn fixtures(dir: &str) -> Vec<(String, String)> {
    let root: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "src/installer/json_edit/fixtures",
        dir,
    ]
    .iter()
    .collect();
    let mut files: Vec<(String, String)> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&path).unwrap())
        })
        .collect();
    files.sort();
    files
}

fn fixture(name: &str) -> String {
    fixtures("settings")
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no fixture settings/{name}"))
        .1
}

/// The settings fixtures for which Connect then Disconnect gives back the original bytes.
fn round_trip_fixtures() -> Vec<(String, String)> {
    fixtures("settings")
        .into_iter()
        .filter(|(name, _)| name != "stale-nakama-path.json" && name != "mixed-group.json")
        .collect()
}
