//! The intake the app's ingest server uses: launching apps and process start times from the live
//! process table, and the ignore list in effect.

use std::sync::Arc;

use nakama_schema::Timestamp;

use crate::ignore::Ignore;
use crate::launcher::{Launcher, LauncherCache};
use crate::liveness::CLOCK_STEP_TOLERANCE;
use crate::store::Intake;

/// Resolves each new agent process's launching app from the process table
/// ([`crate::launcher::of_process`]) and drops the events of sessions the ignore list matches when
/// they arrive ([`crate::ignore`]): by folder first, which costs nothing, then by launcher. The
/// list is read for every event, so a change takes effect at once.
#[derive(Debug)]
pub struct LiveIntake {
    ignore: Arc<Ignore>,
    /// Each process's launcher, so the events of a session dropped for its launcher (whose
    /// launcher is never stored) do not walk the process table each time.
    launchers: LauncherCache,
}

impl LiveIntake {
    /// An intake that ignores what `ignore` lists.
    #[must_use]
    pub fn new(ignore: Arc<Ignore>) -> Self {
        Self {
            ignore,
            launchers: LauncherCache::default(),
        }
    }
}

impl Intake for LiveIntake {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn launcher(&mut self, pid: u32, seen_at: Timestamp) -> Option<Launcher> {
        self.launchers.of_process(pid, seen_at)
    }

    fn process_started(&mut self, pid: u32, seen_at: Timestamp) -> Option<Timestamp> {
        let info = nakama_proc::info(pid)?;
        let started = Timestamp::from_micros(info.started_micros);
        // A process that started after the event cannot have sent it, give or take the wall
        // clock stepping back.
        let latest = seen_at
            .as_micros()
            .saturating_add(u64::try_from(CLOCK_STEP_TOLERANCE.as_micros()).unwrap_or(u64::MAX));
        (started.as_micros() <= latest).then_some(started)
    }

    fn ignores_folders(&self, folders: &[&str]) -> bool {
        let matcher = self.ignore.matcher();
        folders.iter().any(|folder| matcher.hides_folder(folder))
    }

    fn ignores_launcher(&self, launcher: &Launcher) -> bool {
        self.ignore.matcher().hides_launcher(launcher)
    }
}
