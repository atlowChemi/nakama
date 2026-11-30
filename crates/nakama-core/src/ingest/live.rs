//! The intake the app's ingest server uses: launching apps from the live process table, and the
//! ignore list in effect.

use std::sync::Arc;

use nakama_schema::Timestamp;

use crate::ignore::Ignore;
use crate::launcher::{self, Launcher};
use crate::store::Intake;

/// Resolves each new agent process's launching app from the process table
/// ([`launcher::of_process`]) and drops the events of sessions the ignore list matches when they
/// arrive ([`crate::ignore`]). The list is read for every event, so a change takes effect at once.
#[derive(Debug, Clone)]
pub struct LiveIntake {
    ignore: Arc<Ignore>,
}

impl LiveIntake {
    /// An intake that ignores what `ignore` lists.
    #[must_use]
    pub const fn new(ignore: Arc<Ignore>) -> Self {
        Self { ignore }
    }
}

impl Intake for LiveIntake {
    fn resolves_launchers(&self) -> bool {
        true
    }

    fn launcher(&mut self, pid: u32, seen_at: Timestamp) -> Option<Launcher> {
        launcher::of_process(pid, seen_at)
    }

    fn ignores(&self, folders: &[&str], launcher: Option<&Launcher>) -> bool {
        self.ignore
            .matcher()
            .hides(folders.iter().copied(), launcher)
    }
}
