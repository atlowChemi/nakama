//! Nakama's backend core: ingest, status reducer, storage, liveness and the installer.
//!
//! See `docs/prd/03-session-ingest-and-status.md`.

pub mod ingest;
pub mod installer;
pub mod reducer;
pub mod store;
