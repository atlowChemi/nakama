//! Nakama's backend core: ingest, status reducer, storage, liveness, the installer, and which
//! repository a project folder belongs to.
//!
//! See `docs/prd/03-session-ingest-and-status.md`.

pub mod ingest;
pub mod installer;
pub mod reducer;
pub mod retention;
pub mod store;
pub mod worktree;
