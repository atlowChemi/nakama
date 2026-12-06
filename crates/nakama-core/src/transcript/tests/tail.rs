//! Following a transcript as it grows, is cut short or replaced.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::transcript::{Chunk, MAX_BYTES_PER_READ, Progress, Tail, Unavailable};

/// What one read handed out, as text; a reset as `<reset>` and a skipped line as `<oversized>`.
/// Lines must be whole UTF-8.
fn read(tail: &mut Tail) -> Result<Vec<String>, Unavailable> {
    let mut out = Vec::new();
    let progress = tail.read(|chunk| {
        out.push(match chunk {
            Chunk::Reset => "<reset>".to_owned(),
            Chunk::Line { line, .. } | Chunk::Rejoined { line, .. } => {
                String::from_utf8(line.to_vec()).unwrap()
            }
            Chunk::Oversized => "<oversized>".to_owned(),
        });
    })?;
    assert_eq!(progress, Progress::Done);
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

#[test]
fn a_file_cut_and_grown_again_past_where_it_was_read_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let start = "a".repeat(300);
    append(&path, &format!("{start}\nx\n"));
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), [start.as_str(), "x"]);
    // The first 256 bytes and the length still fit; the byte before where reading resumes no
    // longer ends a line.
    fs::write(&path, format!("{start}bbbb\n")).unwrap();
    assert_eq!(
        read(&mut tail).unwrap(),
        ["<reset>".to_owned(), format!("{start}bbbb")]
    );
}

#[test]
fn a_character_split_between_reads_comes_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    // Split by the read buffer: `é` straddles the first 256 KiB.
    let before = "x".repeat(256 * 1024 - 1);
    append(&path, &format!("{before}é\n"));
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), [format!("{before}é")]);

    // Split by the writer: half of `é` now, half later.
    let bytes = "é".as_bytes();
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(&[b'{', bytes[0]]).unwrap();
    assert_eq!(read(&mut tail).unwrap(), Vec::<String>::new());
    file.write_all(&[bytes[1], b'}', b'\n']).unwrap();
    assert_eq!(read(&mut tail).unwrap(), ["{é}"]);
}

#[test]
fn a_line_over_the_limit_is_skipped_unread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &format!("short\n{}\nafter\n", "x".repeat(20)));
    let mut tail = Tail::new(&path).with_max_line(10);
    assert_eq!(read(&mut tail).unwrap(), ["short", "<oversized>", "after"]);
    // Still being written when the limit is passed: dropped until its newline.
    append(&path, &"y".repeat(20));
    assert_eq!(read(&mut tail).unwrap(), Vec::<String>::new());
    append(&path, "yyy\nlast\n");
    assert_eq!(read(&mut tail).unwrap(), ["<oversized>", "last"]);
}

#[test]
fn a_line_finished_by_a_later_read_says_where_the_new_bytes_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "{\"type\":\"us");
    let mut tail = Tail::new(&path);
    assert_eq!(read(&mut tail).unwrap(), Vec::<String>::new());
    append(&path, "{\"next\":1}\nwhole\n");
    let mut chunks = Vec::new();
    tail.read(|chunk| {
        chunks.push(match chunk {
            Chunk::Rejoined {
                line, resumed_at, ..
            } => (line.to_vec(), Some(resumed_at)),
            Chunk::Line { line, .. } => (line.to_vec(), None),
            other => panic!("{other:?}"),
        });
    })
    .unwrap();
    assert_eq!(
        chunks,
        [
            (b"{\"type\":\"us{\"next\":1}".to_vec(), Some(11)),
            (b"whole".to_vec(), None)
        ]
    );
}

#[test]
fn a_long_file_is_read_over_several_calls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let line = "z".repeat(1024 * 1024 - 1);
    let count = MAX_BYTES_PER_READ / (1024 * 1024) + 2;
    append(&path, &format!("{line}\n").repeat(count));
    let mut tail = Tail::new(&path);
    let mut lines = 0;
    let mut calls = Vec::new();
    loop {
        let progress = tail
            .read(|chunk| {
                assert!(matches!(chunk, Chunk::Line { line: l, .. } | Chunk::Rejoined { line: l, .. } if l.len() == line.len()));
                lines += 1;
            })
            .unwrap();
        calls.push(progress);
        if progress == Progress::Done {
            break;
        }
    }
    assert_eq!(lines, count);
    assert_eq!(calls, [Progress::More, Progress::Done]);
}

/// Each line handed out says where it starts in the file (CNV-8): across reads, a line finished
/// by a later read, a line that spans the reader's own chunks, and after a reset.
#[test]
fn each_line_says_where_it_starts() {
    fn places(tail: &mut Tail) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        loop {
            let progress = tail
                .read(|chunk| match chunk {
                    Chunk::Line { line, at } | Chunk::Rejoined { line, at, .. } => {
                        let text = String::from_utf8_lossy(&line[..line.len().min(8)]);
                        out.push((text.into_owned(), at));
                    }
                    Chunk::Reset => out.push(("<reset>".to_owned(), 0)),
                    Chunk::Oversized => out.push(("<oversized>".to_owned(), 0)),
                })
                .unwrap();
            if progress == Progress::Done {
                return out;
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, "one\ntwo\nthr");
    let mut tail = Tail::new(&path);
    assert_eq!(
        places(&mut tail),
        [("one".to_owned(), 0), ("two".to_owned(), 4)]
    );
    append(&path, "ee\n");
    assert_eq!(places(&mut tail), [("three".to_owned(), 8)]);
    // A line longer than the reader's chunk, after a short one.
    let long = "L".repeat(600 * 1024);
    append(&path, &format!("x\n{long}\nend\n"));
    assert_eq!(
        places(&mut tail),
        [
            ("x".to_owned(), 14),
            ("LLLLLLLL".to_owned(), 16),
            ("end".to_owned(), 16 + long.len() as u64 + 1)
        ]
    );
    fs::write(&path, "new\nfile\n").unwrap();
    assert_eq!(
        places(&mut tail),
        [
            ("<reset>".to_owned(), 0),
            ("new".to_owned(), 0),
            ("file".to_owned(), 4)
        ]
    );
}
