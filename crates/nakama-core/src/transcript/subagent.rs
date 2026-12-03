//! A sub-agent's own transcript (CNV-P1): `<session id>/subagents/agent-<agent id>.jsonl` beside
//! the session's transcript, with `agent-<agent id>.meta.json` describing it. The session's
//! transcript holds none of the sub-agent's lines.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The longest agent id accepted.
const MAX_AGENT_ID: usize = 128;

/// The path of sub-agent `agent_id`'s transcript, for the session whose transcript is
/// `session_transcript`. `None` when `agent_id` could name another path (anything but letters,
/// digits, `-` and `_`).
#[must_use]
pub fn subagent_transcript(session_transcript: &Path, agent_id: &str) -> Option<PathBuf> {
    subagent_file(session_transcript, agent_id, "jsonl")
}

fn subagent_file(session_transcript: &Path, agent_id: &str, extension: &str) -> Option<PathBuf> {
    let valid = !agent_id.is_empty()
        && agent_id.len() <= MAX_AGENT_ID
        && agent_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return None;
    }
    let stem = session_transcript.file_stem()?;
    let folder = session_transcript.parent()?.join(stem).join("subagents");
    Some(folder.join(format!("agent-{agent_id}.{extension}")))
}

/// What Claude Code records about a sub-agent beside its transcript.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct SubagentMeta {
    /// The sub-agent's type (`general-purpose`).
    #[serde(default)]
    pub agent_type: Option<String>,
    /// The launching call's description.
    #[serde(default)]
    pub description: Option<String>,
    /// The launching call's id.
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// Whether it has finished.
    #[serde(default)]
    pub finished: Option<bool>,
}

/// Reads sub-agent `agent_id`'s description. `Ok(None)` when there is none, or it is not valid.
///
/// # Errors
///
/// When the file is there but cannot be read.
pub fn subagent_meta(
    session_transcript: &Path,
    agent_id: &str,
) -> io::Result<Option<SubagentMeta>> {
    let Some(path) = subagent_file(session_transcript, agent_id, "meta.json") else {
        return Ok(None);
    };
    match fs::read(&path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
