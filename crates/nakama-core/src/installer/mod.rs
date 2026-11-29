//! The installer (PRD 05): adds Nakama's entries to agents' config files and removes them again.
//!
//! [`json_edit`] edits a JSON file's text while keeping every other byte (INS-1). The integration
//! targets, backups and the guard script build on it (INS-2).

pub mod json_edit;
