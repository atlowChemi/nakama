//! Tests for the JSON editor: the INS-P1 corpus (AC-1), formatting, strictness (Q37), Claude Code
//! rewrites (Q38), and a seeded fuzz test.

mod corpus;
mod formatting;
mod fuzz;
mod plan;
mod strict;
mod user_changes;

use std::path::PathBuf;

use super::{Dialect, Document, EditMarker};

/// Every `*.json` fixture in `fixtures/<dir>`, by file name, read as bytes and decoded as UTF-8.
fn fixtures(dir: &str) -> Vec<(String, String)> {
    let root: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "src/installer/json_edit/fixtures",
        dir,
    ]
    .iter()
    .collect();
    let mut files: Vec<(String, String)> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
            (name, text)
        })
        .collect();
    files.sort();
    files
}

fn fixture(dir: &str, name: &str) -> String {
    fixtures(dir)
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no fixture {dir}/{name}"))
        .1
}

fn doc(text: &str) -> Document {
    Document::parse(text, Dialect::Json).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// Stores and loads the marker as INS-2 will, so every test also proves it survives serde.
fn stored(marker: &EditMarker) -> EditMarker {
    serde_json::from_str(&serde_json::to_string(marker).unwrap()).unwrap()
}

/// What Claude Code writes when it saves a config: `JSON.stringify(value, null, 2)` plus a final
/// newline. `serde_json`'s map sorts keys, so this also reorders them, as Claude Code does.
fn claude_code_rewrite(text: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    format!("{}\n", serde_json::to_string_pretty(&value).unwrap())
}

/// Collapses the containers Nakama filled back to `[]` or `{}` when only whitespace is left in
/// them, the one difference Q38 allows after a Claude Code rewrite.
fn collapse_filled(text: &str, marker: &EditMarker) -> String {
    let mut doc = doc(text);
    for filled in &marker.filled {
        let range = doc.lookup(&filled.path).unwrap().and_then(|node| {
            let inner = node.start + 1..node.end - 1;
            (node.is_container() && doc.as_str()[inner.clone()].trim().is_empty()).then_some(inner)
        });
        if let Some(range) = range {
            doc.splice(range, "").unwrap();
        }
    }
    doc.into_string()
}
