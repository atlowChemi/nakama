//! Nakama's backend core: ingest, status reducer, storage, liveness, the installer, which
//! repository a project folder belongs to, which app launched a session, which sessions to
//! ignore, and reading a conversation from its transcript.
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
pub mod transcript;
pub mod worktree;
