//! Format-preserving edits to JSON config files (PRD 05 FR-2 and AC-1, INS-1).
//!
//! Nakama adds, replaces and removes its own entries in files other tools own, such as Claude
//! Code's `~/.claude/settings.json` and `~/.claude.json`, and must leave every other byte alone.
//! [INS-P1](../../../../../docs/probes/INS-P1-config-merge.md) chose the approach: a **span-guided
//! text splice** plus an install marker. A CST editor and parse-and-reserialize both rewrote the
//! owner's real file.
//!
//! A [`Document`] parses the text with a strict parser that records each value's byte range, then
//! edits the text directly:
//!
//! - **Insert** a member or element after the container's last child, on a new line with that
//!   child's indentation, or on the same line if the children are inline. Into an empty container
//!   it goes on its own line, one indent unit in from the container's line, or inline when the
//!   enclosing container is written on one line (a compact file). New values are rendered in the
//!   file's own indent unit and separators, with the line ending used just before the edit.
//! - **Remove** a child from the end of the previous sibling (its comma, the whitespace and the
//!   child), or, for the first child, up to the next sibling. Removing the last child puts back the
//!   container's original interior from the [`EditMarker`].
//! - The document is parsed again after every edit, so each step sees exact offsets.
//!
//! Inserting appends after the last child and removing the last child is its exact inverse, so with
//! the marker, Connect then Disconnect gives back the original bytes when nothing else wrote the
//! file (AC-1). When Claude Code rewrote the file in between (as `JSON.stringify` output, maybe with
//! its keys reordered), Disconnect gives back the file as Claude Code wrote it with only Nakama's
//! entries removed; a container Nakama filled gets its original interior back, which may be the
//! two-line empty form `JSON.stringify` would write as `[]` (spec question Q38).
//!
//! Disconnect never discards a change made after Connect: a replaced value comes back only while it
//! still reads exactly as Nakama wrote it, and a key Nakama created is pruned only when Disconnect
//! itself emptied it.
//!
//! Files must be strict JSON ([`Dialect::Json`]): a file with comments or trailing commas is
//! refused with a [`ParseError`] whose [`ParseError::is_jsonc`] is true, and nothing is edited
//! (Q37). The parser accepts what `serde_json` accepts, depth limit and number range included,
//! with one exception: a lone surrogate escape is kept, as `JSON.parse` keeps it. Reading that one
//! value gives [`EditError::Unreadable`]; nothing else is affected. JSONC, for OpenCode's config later, is a new [`Dialect`] whose parser skips comments and
//! trailing commas; the splice itself works from value spans and stays as it is.
//!
//! This module edits text only. Reading and writing files, backups, locking and the entries
//! themselves belong to the integration targets (INS-2).
//!
//! # A plan can stop halfway
//!
//! Each method either fails before it changes anything or makes its whole edit, but a plan of
//! several edits can fail halfway (a `hooks` key that is not an object, say). Callers edit a
//! [`Document`] in memory and drop it on any error, writing nothing.

mod marker;
mod parse;
mod style;

#[cfg(test)]
mod tests;

pub use marker::{EditMarker, JsonPath, Segment};
pub use parse::{ParseError, ParseErrorKind};

use std::fmt;
use std::ops::Range;

use serde::Serialize;
use serde_json::Value;

use parse::{Kind, Node};
use style::{Layout, Style, line_indent, line_start, starts_line};

/// The syntax a file is parsed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Dialect {
    /// Strict JSON (RFC 8259), as Claude Code's files must be (Q37).
    #[default]
    Json,
}

/// An object or an array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Object,
    Array,
}

impl Container {
    fn empty(self) -> &'static str {
        match self {
            Self::Object => "{}",
            Self::Array => "[]",
        }
    }

    fn matches(self, node: &Node) -> bool {
        matches!(
            (self, &node.kind),
            (Self::Object, Kind::Object(_)) | (Self::Array, Kind::Array(_))
        )
    }
}

/// Why an edit could not be made. The document is unchanged when a method returns one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditError {
    /// The container the edit needs is not in the document.
    NotFound { path: JsonPath },
    /// A value is there, but not the kind of container the edit needs.
    WrongType { path: JsonPath, expected: Container },
    /// [`Document::insert_member`] found the key already there.
    AlreadyExists { path: JsonPath },
    /// An object on the path has the same key more than once, so which one counts is ambiguous.
    DuplicateKey { path: JsonPath },
    /// The value is valid JSON that `serde_json` cannot hold (a lone surrogate escape).
    Unreadable { path: JsonPath },
    /// The top-level value cannot be removed.
    RootPath,
    /// The value to write could not be serialized.
    Serialize(String),
    /// An edit produced text that does not parse. A bug in this module; nothing was changed.
    Internal(ParseError),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { path } => write!(f, "{path} is missing"),
            Self::WrongType { path, expected } => {
                let what = match expected {
                    Container::Object => "an object",
                    Container::Array => "an array",
                };
                write!(f, "{path} is not {what}")
            }
            Self::AlreadyExists { path } => write!(f, "{path} already exists"),
            Self::DuplicateKey { path } => write!(f, "{path} appears more than once"),
            Self::Unreadable { path } => write!(f, "{path} cannot be read"),
            Self::RootPath => f.write_str("the top-level value cannot be removed"),
            Self::Serialize(message) => write!(f, "cannot serialize the entry: {message}"),
            Self::Internal(error) => {
                write!(f, "internal error, edit produced invalid JSON: {error}")
            }
        }
    }
}

impl std::error::Error for EditError {}

/// A JSON file's text, edited in place.
#[derive(Debug, Clone)]
pub struct Document {
    text: String,
    root: Node,
    style: Style,
    dialect: Dialect,
    /// Containers this document emptied by removing their last child, for
    /// [`prune_created`](Self::prune_created).
    emptied: Vec<JsonPath>,
}

impl Document {
    /// Parses `text`.
    ///
    /// # Errors
    ///
    /// [`ParseError`] if `text` is not valid in `dialect`; for [`Dialect::Json`], a comment or a
    /// trailing comma is refused with [`ParseError::is_jsonc`] set.
    pub fn parse(text: impl Into<String>, dialect: Dialect) -> Result<Self, ParseError> {
        let text = text.into();
        let root = Self::parse_text(&text, dialect)?;
        let style = Style::detect(&text, &root);
        Ok(Self {
            text,
            root,
            style,
            dialect,
            emptied: Vec::new(),
        })
    }

    fn parse_text(text: &str, dialect: Dialect) -> Result<Node, ParseError> {
        match dialect {
            Dialect::Json => parse::parse(text),
        }
    }

    /// The current text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.text
    }

    /// The value at `path`, decoded, or `None` if there is none (a key or index that is missing, or
    /// a step into a value that is not a container).
    ///
    /// # Errors
    ///
    /// [`EditError::DuplicateKey`] or [`EditError::Unreadable`].
    pub fn value(&self, path: &JsonPath) -> Result<Option<Value>, EditError> {
        let Some(raw) = self.raw(path)? else {
            return Ok(None);
        };
        serde_json::from_str(raw)
            .map(Some)
            .map_err(|_| EditError::Unreadable { path: path.clone() })
    }

    /// The text of the value at `path`, exactly as written.
    ///
    /// # Errors
    ///
    /// [`EditError::DuplicateKey`].
    pub fn raw(&self, path: &JsonPath) -> Result<Option<&str>, EditError> {
        Ok(self.lookup(path)?.map(|n| &self.text[n.start..n.end]))
    }

    /// Makes sure `object` has a container of kind `kind` at `key`, creating an empty one if the key
    /// is missing and recording it in `marker` as created. Returns the container's path.
    ///
    /// # Errors
    ///
    /// [`EditError::WrongType`] if the key holds something else; [`EditError::NotFound`] or
    /// [`EditError::WrongType`] if `object` is missing or not an object.
    pub fn ensure(
        &mut self,
        object: &JsonPath,
        key: &str,
        kind: Container,
        marker: &mut EditMarker,
    ) -> Result<JsonPath, EditError> {
        let path = object.key(key);
        match self.lookup(&path)? {
            Some(node) if kind.matches(node) => Ok(path),
            Some(_) => Err(EditError::WrongType {
                path,
                expected: kind,
            }),
            None => {
                self.insert_child(object, Some(key), kind.empty(), marker)?;
                marker.record_created(path.clone());
                Ok(path)
            }
        }
    }

    /// Adds `key: value` as the last member of `object`. Returns the new member's path.
    ///
    /// # Errors
    ///
    /// [`EditError::AlreadyExists`] if the key is there; [`EditError::NotFound`] or
    /// [`EditError::WrongType`] if `object` is missing or not an object.
    pub fn insert_member<T: Serialize + ?Sized>(
        &mut self,
        object: &JsonPath,
        key: &str,
        value: &T,
        marker: &mut EditMarker,
    ) -> Result<JsonPath, EditError> {
        let path = object.key(key);
        if self.lookup(&path)?.is_some() {
            return Err(EditError::AlreadyExists { path });
        }
        self.insert_child(object, Some(key), &to_json(value)?, marker)?;
        Ok(path)
    }

    /// Adds `value` as the last element of `array`. Returns the new element's path.
    ///
    /// # Errors
    ///
    /// [`EditError::NotFound`] or [`EditError::WrongType`] if `array` is missing or not an array.
    pub fn append<T: Serialize + ?Sized>(
        &mut self,
        array: &JsonPath,
        value: &T,
        marker: &mut EditMarker,
    ) -> Result<JsonPath, EditError> {
        self.insert_child(array, None, &to_json(value)?, marker)?;
        let len = match self.lookup(array)?.map(|n| &n.kind) {
            Some(Kind::Array(elements)) => elements.len(),
            _ => 0,
        };
        Ok(array.index(len.saturating_sub(1)))
    }

    /// Replaces the value at `path` with `value`, rendered at that position in the file's style.
    /// For Nakama's own entries (a stale one, say); nothing is recorded.
    ///
    /// # Errors
    ///
    /// [`EditError::NotFound`] if there is no value at `path`.
    pub fn replace<T: Serialize + ?Sized>(
        &mut self,
        path: &JsonPath,
        value: &T,
    ) -> Result<(), EditError> {
        let src = to_json(value)?;
        let node = self
            .lookup(path)?
            .ok_or_else(|| EditError::NotFound { path: path.clone() })?;
        let range = node.start..node.end;
        let base = line_indent(&self.text, node.start).to_owned();
        let layout = if self.is_multiline_parent(path)? {
            Layout::Pretty { base: &base }
        } else {
            Layout::Inline
        };
        let rendered = self.render(&src, layout, range.start)?;
        self.splice(range, &rendered)
    }

    /// Like [`replace`](Self::replace), for a value that is not Nakama's (a status line command it
    /// wraps): records the value's raw literal and the literal Nakama wrote in its place, so
    /// [`restore_original`](Self::restore_original) can put the original back as written.
    ///
    /// If the path is already recorded and its value is still the one Nakama wrote (a repair
    /// rewrapping with a new path), the first original is kept. If the value changed since (the user
    /// set a new status line, which Nakama now wraps again), the new value becomes the original, so a
    /// later Disconnect gives back the user's newer command.
    ///
    /// # Errors
    ///
    /// As [`replace`](Self::replace).
    pub fn replace_keeping_original<T: Serialize + ?Sized>(
        &mut self,
        path: &JsonPath,
        value: &T,
        marker: &mut EditMarker,
    ) -> Result<(), EditError> {
        let current = self
            .raw(path)?
            .ok_or_else(|| EditError::NotFound { path: path.clone() })?
            .to_owned();
        self.replace(path, value)?;
        let written = self.raw(path)?.unwrap_or_default().to_owned();
        marker.record_replaced(path.clone(), &current, written);
        Ok(())
    }

    /// Puts back the literal [`replace_keeping_original`](Self::replace_keeping_original) recorded
    /// for `path`, but only while the value there is still exactly the literal Nakama wrote.
    ///
    /// Returns false, changing nothing, if none is recorded, `path` is missing, or the value changed
    /// since Nakama wrote it (the user edited the command inside the wrapper, or Claude Code rewrote
    /// the file). The caller then removes only its own wrapper from the current value, so
    /// Disconnect never discards a change made after Connect.
    ///
    /// # Errors
    ///
    /// [`EditError::DuplicateKey`].
    pub fn restore_original(
        &mut self,
        path: &JsonPath,
        marker: &EditMarker,
    ) -> Result<bool, EditError> {
        let Some(record) = marker.replaced_at(path) else {
            return Ok(false);
        };
        let Some(node) = self.lookup(path)? else {
            return Ok(false);
        };
        if self.text[node.start..node.end] != record.written {
            return Ok(false);
        }
        let range = node.start..node.end;
        self.splice(range, &record.original)?;
        Ok(true)
    }

    /// Removes the member or element at `path`. If it was its container's last child, the
    /// container's interior from `marker` comes back (if Nakama filled it), otherwise the container
    /// is left as `{}` or `[]`. Returns false, changing nothing, if there is nothing at `path`.
    ///
    /// # Errors
    ///
    /// [`EditError::RootPath`] for the top-level value; [`EditError::DuplicateKey`].
    pub fn remove(&mut self, path: &JsonPath, marker: &EditMarker) -> Result<bool, EditError> {
        let (parent, last) = path.split_last().ok_or(EditError::RootPath)?;
        let Some(container) = self.lookup(&parent)? else {
            return Ok(false);
        };
        let index = match (&container.kind, last) {
            (Kind::Object(members), Segment::Key(key)) => {
                let mut found = members
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| !m.lossy && &m.key == key);
                let Some((index, _)) = found.next() else {
                    return Ok(false);
                };
                if found.next().is_some() {
                    return Err(EditError::DuplicateKey { path: path.clone() });
                }
                index
            }
            (Kind::Array(elements), Segment::Index(index)) if *index < elements.len() => *index,
            _ => return Ok(false),
        };
        let spans = container.child_spans();
        let emptied = spans.len() == 1;
        let (range, with) = if index > 0 {
            (spans[index - 1].1..spans[index].1, "")
        } else if let Some(&(next_start, _)) = spans.get(1) {
            (spans[0].0..next_start, "")
        } else {
            (
                container.start + 1..container.end - 1,
                marker.interior(&parent).unwrap_or(""),
            )
        };
        self.splice(range, with)?;
        if emptied && !self.emptied.contains(&parent) {
            self.emptied.push(parent);
        }
        Ok(true)
    }

    /// Removes every element of `array` that `matches`, last first. Returns how many it removed;
    /// none if `array` is missing or not an array.
    ///
    /// # Errors
    ///
    /// As [`remove`](Self::remove).
    pub fn remove_elements_where(
        &mut self,
        array: &JsonPath,
        mut matches: impl FnMut(&Value) -> bool,
        marker: &EditMarker,
    ) -> Result<usize, EditError> {
        let Some(Node {
            kind: Kind::Array(elements),
            ..
        }) = self.lookup(array)?
        else {
            return Ok(0);
        };
        // An element `serde_json` cannot read (a lone surrogate escape) is not Nakama's.
        let hits: Vec<usize> = elements
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                serde_json::from_str(&self.text[e.start..e.end]).is_ok_and(|v: Value| matches(&v))
            })
            .map(|(index, _)| index)
            .collect();
        for &index in hits.iter().rev() {
            self.remove(&array.index(index), marker)?;
        }
        Ok(hits.len())
    }

    /// Removes the keys `marker` records as created that this document emptied, deepest first.
    ///
    /// A created key goes only when it is an empty container *and* an earlier
    /// [`remove`](Self::remove) on this document took out its last child (Nakama's entry, or a
    /// created key inside it pruned just before). A created key that holds anything else stays, and
    /// so does one that was already empty before this Disconnect: the user may have written their
    /// own empty `"hooks": {}` there, and Disconnect never discards a change made after Connect.
    /// Run the whole Disconnect (removals, then this) on one document.
    ///
    /// # Errors
    ///
    /// [`EditError::DuplicateKey`].
    pub fn prune_created(&mut self, marker: &EditMarker) -> Result<(), EditError> {
        let mut created: Vec<&JsonPath> = marker.created.iter().collect();
        created.sort_by_key(|path| std::cmp::Reverse(path.len()));
        for path in created {
            let empty = self
                .lookup(path)?
                .is_some_and(|node| node.is_container() && node.child_spans().is_empty());
            if empty && self.emptied.contains(path) {
                self.remove(path, marker)?;
            }
        }
        Ok(())
    }

    /// The node at `path`, if any.
    fn lookup(&self, path: &JsonPath) -> Result<Option<&Node>, EditError> {
        let mut node = &self.root;
        for (depth, segment) in path.segments().iter().enumerate() {
            node = match (&node.kind, segment) {
                (Kind::Object(members), Segment::Key(key)) => {
                    let mut found = members.iter().filter(|m| !m.lossy && &m.key == key);
                    let Some(member) = found.next() else {
                        return Ok(None);
                    };
                    if found.next().is_some() {
                        return Err(EditError::DuplicateKey {
                            path: path.prefix(depth + 1),
                        });
                    }
                    &member.value
                }
                (Kind::Array(elements), Segment::Index(index)) => match elements.get(*index) {
                    Some(element) => element,
                    None => return Ok(None),
                },
                _ => return Ok(None),
            };
        }
        Ok(Some(node))
    }

    /// Whether the container holding `path` is written over several lines (true for the top level).
    fn is_multiline_parent(&self, path: &JsonPath) -> Result<bool, EditError> {
        let Some((parent, _)) = path.split_last() else {
            return Ok(true);
        };
        Ok(self
            .lookup(&parent)?
            .is_some_and(|n| self.text[n.start..n.end].contains('\n')))
    }

    /// Renders `src` (compact JSON from `serde_json`) in this file's style, with the line ending
    /// used at byte `at`.
    fn render(&self, src: &str, layout: Layout<'_>, at: usize) -> Result<String, EditError> {
        let node = parse::parse(src).map_err(EditError::Internal)?;
        let mut style = self.style.clone();
        style.newline = self.newline_at(at);
        Ok(style.render(src, &node, layout))
    }

    /// The line ending just before byte `pos`'s line, so a file that mixes CRLF and LF gets the one
    /// used where the edit is. On the first line, the file's first line ending.
    fn newline_at(&self, pos: usize) -> &'static str {
        match line_start(&self.text, pos) {
            0 => self.style.newline,
            start if start >= 2 && self.text.as_bytes()[start - 2] == b'\r' => "\r\n",
            _ => "\n",
        }
    }

    /// Inserts a child (a member if `key` is given) after the last child of `container`.
    fn insert_child(
        &mut self,
        container: &JsonPath,
        key: Option<&str>,
        src: &str,
        marker: &mut EditMarker,
    ) -> Result<(), EditError> {
        let expected = if key.is_some() {
            Container::Object
        } else {
            Container::Array
        };
        let node = match self.lookup(container)? {
            Some(node) if expected.matches(node) => node,
            Some(_) => {
                return Err(EditError::WrongType {
                    path: container.clone(),
                    expected,
                });
            }
            None => {
                return Err(EditError::NotFound {
                    path: container.clone(),
                });
            }
        };
        let prefix = match key {
            Some(key) => format!("{}{}", to_json(key)?, self.style.colon),
            None => String::new(),
        };
        let (start, end) = (node.start, node.end);
        let spans = node.child_spans();

        if let Some(&(last_start, last_end)) = spans.last() {
            let insert = if starts_line(&self.text, last_start) {
                let newline = self.newline_at(last_start);
                let indent = line_indent(&self.text, last_start).to_owned();
                let child = self.render(src, Layout::Pretty { base: &indent }, last_start)?;
                format!(",{newline}{indent}{prefix}{child}")
            } else {
                let sep = match spans.len() {
                    n if n >= 2 => &self.text[spans[n - 2].1..spans[n - 1].0],
                    _ => "",
                };
                let sep = if sep.is_empty() || sep.contains('\n') {
                    self.style.comma.clone()
                } else {
                    sep.to_owned()
                };
                let child = self.render(src, Layout::Inline, last_start)?;
                format!("{sep}{prefix}{child}")
            };
            return self.splice(last_end..last_end, &insert);
        }

        let interior = self.text[start + 1..end - 1].to_owned();
        let replacement = if self.is_multiline_parent(container)? {
            let newline = self.newline_at(start);
            let indent = line_indent(&self.text, start).to_owned();
            let child_indent = format!("{indent}{}", self.style.unit);
            let child = self.render(
                src,
                Layout::Pretty {
                    base: &child_indent,
                },
                start,
            )?;
            format!("{newline}{child_indent}{prefix}{child}{newline}{indent}")
        } else {
            format!("{prefix}{}", self.render(src, Layout::Inline, start)?)
        };
        self.splice(start + 1..end - 1, &replacement)?;
        marker.record_filled(container.clone(), &interior);
        Ok(())
    }

    /// Replaces `range` with `with` and parses again. On a parse failure nothing changes.
    fn splice(&mut self, range: Range<usize>, with: &str) -> Result<(), EditError> {
        let mut text = self.text.clone();
        text.replace_range(range, with);
        let root = Self::parse_text(&text, self.dialect).map_err(EditError::Internal)?;
        self.text = text;
        self.root = root;
        Ok(())
    }
}

/// Compact JSON for `value`. `serde_json` keeps struct field order and escapes as `JSON.stringify`
/// does (raw non-ASCII, `\uXXXX` for control characters only).
fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, EditError> {
    serde_json::to_string(value).map_err(|e| EditError::Serialize(e.to_string()))
}
