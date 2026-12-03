//! Following a transcript as it grows, is cut short or replaced.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::transcript::{Chunk, Tail, Unavailable};

/// What one read handed out, as text; a reset as `<reset>`.
fn read(tail: &mut Tail) -> Result<Vec<String>, Unavailable> {
    let mut out = Vec::new();
    tail.read(|chunk| {
        out.push(match chunk {
            Chunk::Reset => "<reset>".to_owned(),
            Chunk::Line(line) => String::from_utf8(line.to_vec()).unwrap(),
        });
    })?;
    Ok(out)
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

#[test]
fn appended_lines_are_read_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "one\ntwo\n");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), ["one", "two"]);
    assert_eq!(read(&mut tail).unwrap(), Vec::<String>::new());
    append(&path, "three\n");
    assert_eq!(read(&mut tail).unwrap(), ["three"]);
}

#[test]
fn a_half_written_line_waits_for_its_newline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "one\n{\"type\":\"us");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), ["one"]);
    append(&path, "er\"}");
    assert_eq!(read(&mut tail).unwrap(), Vec::<String>::new());
    append(&path, "\nnext\n");
    assert_eq!(read(&mut tail).unwrap(), ["{\"type\":\"user\"}", "next"]);
}

#[test]
fn a_line_longer_than_one_read_comes_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let long = "x".repeat(700 * 1024);
    append(&path, &format!("{long}\nshort\n"));
    let mut tail = Tail::new(&path);
    let lines = read(&mut tail).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].len(), long.len());
    assert_eq!(lines[1], "short");
}

#[test]
fn a_file_cut_short_is_read_again_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "one\ntwo\nthree\n");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap().len(), 3);
    fs::write(&path, "fresh\n").unwrap();
    assert_eq!(read(&mut tail).unwrap(), ["<reset>", "fresh"]);
    append(&path, "more\n");
    assert_eq!(read(&mut tail).unwrap(), ["more"]);
}

#[test]
fn a_file_rewritten_in_place_is_read_again_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "one\n");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), ["one"]);
    // Same file, longer, different start.
    fs::write(&path, "uno\ndos\n").unwrap();
    assert_eq!(read(&mut tail).unwrap(), ["<reset>", "uno", "dos"]);
}

#[test]
fn a_replaced_file_is_read_again_from_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "old\n");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), ["old"]);
    let next = dir.path().join("next.jsonl");
    append(&next, "old\nnew\n");
    fs::rename(&next, &path).unwrap();
    assert_eq!(read(&mut tail).unwrap(), ["<reset>", "old", "new"]);
}

#[test]
fn a_missing_file_is_reported_and_picked_up_when_it_appears() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail), Err(Unavailable::Missing));
    append(&path, "first\n");
    assert_eq!(read(&mut tail).unwrap(), ["first"]);
    fs::remove_file(&path).unwrap();
    assert_eq!(read(&mut tail), Err(Unavailable::Missing));
    append(&path, "again\n");
    assert_eq!(read(&mut tail).unwrap(), ["<reset>", "again"]);
}

#[test]
fn a_folder_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let mut tail = Tail::new(dir.path());
    assert_eq!(read(&mut tail), Err(Unavailable::Unreadable));
}
