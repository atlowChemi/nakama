//! Paths into a document, and the marker that lets Disconnect undo Nakama's edits exactly.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One step of a [`JsonPath`]: an object key or an array index.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Segment {
    Key(String),
    Index(usize),
}

/// Where a value sits in a document: the keys and indices from the top-level value down to it.
/// Serialized as a JSON array of strings (keys) and numbers (indices), for example
/// `["hooks", "Stop", 0]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JsonPath(Vec<Segment>);

impl JsonPath {
    /// The top-level value.
    #[must_use]
    pub fn root() -> Self {
        Self::default()
    }

    /// A path of object keys only, for example `JsonPath::keys(["hooks", "Stop"])`.
    #[must_use]
    pub fn keys<I, S>(keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self(keys.into_iter().map(|k| Segment::Key(k.into())).collect())
    }

    /// This path with an object key added.
    #[must_use]
    pub fn key(&self, key: impl Into<String>) -> Self {
        let mut path = self.clone();
        path.0.push(Segment::Key(key.into()));
        path
    }

    /// This path with an array index added.
    #[must_use]
    pub fn index(&self, index: usize) -> Self {
        let mut path = self.clone();
        path.0.push(Segment::Index(index));
        path
    }

    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.0
    }

    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The parent path and the last step, or `None` for the top-level value.
    #[must_use]
    pub fn split_last(&self) -> Option<(JsonPath, &Segment)> {
        let (last, parent) = self.0.split_last()?;
        Some((JsonPath(parent.to_vec()), last))
    }

    /// Whether `prefix` is this path or one of its ancestors.
    #[must_use]
    pub fn starts_with(&self, prefix: &JsonPath) -> bool {
        self.0.starts_with(&prefix.0)
    }

    pub(super) fn prefix(&self, len: usize) -> JsonPath {
        JsonPath(self.0[..len].to_vec())
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
}

impl fmt::Display for JsonPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("the top-level value");
        }
        for segment in &self.0 {
            match segment {
                Segment::Key(key) => write!(f, "/{}", key.replace('~', "~0").replace('/', "~1"))?,
                Segment::Index(index) => write!(f, "/{index}")?,
            }
        }
        Ok(())
    }
}

/// What Disconnect needs to undo one file's edits byte for byte, besides the tags that find
/// Nakama's entries (PRD 05 FR-6, INS-P1). [`Document`](super::Document) fills it in as it edits,
/// and the caller stores it with the install and passes it back to the next Connect, repair and
/// Disconnect of the same file.
///
/// It records:
///
/// - **`created`**: keys Nakama created to hold its entries (`hooks`, `hooks.Elicitation`, …).
///   [`Document::prune_created`](super::Document::prune_created) removes them again once they are
///   empty, and leaves a key that holds anything else.
/// - **`filled`**: the exact text inside each empty container Nakama put a first child into
///   (`""` for `[]`, `"\n    "` for an array written over two lines). Removing the last child
///   puts that text back. Without it `[]` and `[\n    ]` would come back the same.
/// - **`replaced`**: for each value Nakama replaced but does not own (the status line command it
///   wraps), its `original` literal and the literal Nakama `written` in its place. The original
///   comes back, escapes as written, only while the value still reads exactly as written;
///   otherwise the user changed it and the caller unwraps the current value instead.
///
/// Recording is idempotent: `created` and `filled` ignore a path already recorded, so a second
/// Connect or a repair keeps the original text; `replaced` keeps its original unless the value
/// changed since Nakama wrote it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditMarker {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) created: Vec<JsonPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) filled: Vec<Filled>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) replaced: Vec<Replaced>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Filled {
    pub path: JsonPath,
    pub interior: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Replaced {
    pub path: JsonPath,
    /// The value's literal before Nakama replaced it.
    pub original: String,
    /// The literal Nakama wrote in its place, to tell whether it changed since.
    pub written: String,
}

impl EditMarker {
    /// Whether nothing is recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.created.is_empty() && self.filled.is_empty() && self.replaced.is_empty()
    }

    /// Every path something is recorded for, in no particular order.
    pub fn paths(&self) -> impl Iterator<Item = &JsonPath> {
        self.created
            .iter()
            .chain(self.filled.iter().map(|f| &f.path))
            .chain(self.replaced.iter().map(|r| &r.path))
    }

    /// Forgets every record at `path` or under it: the caller took out what Nakama had there, so
    /// a later Disconnect must not treat the key, or the text inside it, as Nakama's. A key the
    /// user writes there later is then theirs.
    pub fn forget_under(&mut self, path: &JsonPath) {
        self.created.retain(|p| !p.starts_with(path));
        self.filled.retain(|f| !f.path.starts_with(path));
        self.replaced.retain(|r| !r.path.starts_with(path));
    }

    pub(super) fn record_created(&mut self, path: JsonPath) {
        if !self.created.contains(&path) {
            self.created.push(path);
        }
    }

    pub(super) fn record_filled(&mut self, path: JsonPath, interior: &str) {
        if self.interior(&path).is_none() {
            self.filled.push(Filled {
                path,
                interior: interior.to_owned(),
            });
        }
    }

    /// Records that the value at `path`, `current` before the edit, now reads `written`. A record
    /// whose written literal is still what was there keeps its original (Nakama rewrapping its own
    /// value); otherwise `current` is a newer original.
    pub(super) fn record_replaced(&mut self, path: JsonPath, current: &str, written: String) {
        match self.replaced.iter_mut().find(|r| r.path == path) {
            Some(record) => {
                if record.written != current {
                    current.clone_into(&mut record.original);
                }
                record.written = written;
            }
            None => self.replaced.push(Replaced {
                path,
                original: current.to_owned(),
                written,
            }),
        }
    }

    pub(super) fn interior(&self, path: &JsonPath) -> Option<&str> {
        self.filled
            .iter()
            .find(|f| &f.path == path)
            .map(|f| f.interior.as_str())
    }

    pub(super) fn replaced_at(&self, path: &JsonPath) -> Option<&Replaced> {
        self.replaced.iter().find(|r| &r.path == path)
    }
}
