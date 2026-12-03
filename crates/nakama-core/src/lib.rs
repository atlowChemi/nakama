//! Nakama's backend core: ingest, status reducer, storage, liveness, the installer, which
//! repository a project folder belongs to, which app launched a session and which sessions to
//! ignore.
//!
//! See `docs/prd/03-session-ingest-and-status.md`.

pub mod answered;
pub mod ignore;
pub mod ingest;
pub mod installer;
pub mod launcher;
pub mod liveness;
pub mod reducer;
pub mod replies;
pub mod retention;
pub mod store;
pub mod worktree;
