//! INS-P1 probe: add Nakama's entries to a Claude Code config file and remove them again with three
//! editing approaches, and report whether the round trip is byte-identical.
//!
//! Prints byte offsets and line numbers only, never file content, so it is safe to run on private
//! files. Every path is an argument; nothing is read or written by default.
//!
//! ```text
//! json-edit-probe roundtrip --kind settings|global [--exec-form] FILE...
//! json-edit-probe add    --kind K --approach splice|cst|reserialize [--home DIR] [--exec-form] [--sync]
//!                        [--events A,B] IN OUT RECORD_OUT
//! json-edit-probe remove --kind K --approach A IN OUT RECORD_IN
//! json-edit-probe stringify IN OUT        # what Claude Code writes for ~/.claude.json
//! ```

mod editors;
mod nakama;
mod spans;

use editors::{Cst, Reserialize, Splice, stringify};
use nakama::{ALL_EVENTS, Config, Doc, Record};
use std::process::ExitCode;

const APPROACHES: &[&str] = &["splice", "cst", "reserialize"];

fn open(approach: &str, text: &str) -> Box<dyn Doc> {
    match approach {
        "splice" => Box::new(Splice::new(text)),
        "cst" => Box::new(Cst::new(text)),
        "reserialize" => Box::new(Reserialize::new(text)),
        other => panic!("unknown approach {other}"),
    }
}

fn add(approach: &str, kind: &str, cfg: &Config, text: &str) -> Result<(String, Record), String> {
    let mut doc = open(approach, text);
    let mut rec = Record::default();
    match kind {
        "settings" => nakama::add_settings(doc.as_mut(), cfg, &mut rec)?,
        "global" => nakama::add_global(doc.as_mut(), cfg, &mut rec)?,
        other => return Err(format!("unknown kind {other}")),
    }
    Ok((doc.text(), rec))
}

fn remove(approach: &str, kind: &str, text: &str, rec: &Record) -> Result<String, String> {
    let mut doc = open(approach, text);
    match kind {
        "settings" => nakama::remove_settings(doc.as_mut(), rec)?,
        _ => nakama::remove_global(doc.as_mut(), rec)?,
    }
    Ok(doc.text())
}

/// "identical", or where the first difference is (offset and line only, no content).
fn compare(expected: &str, actual: &str) -> String {
    if expected == actual {
        return "identical".into();
    }
    let at = expected
        .bytes()
        .zip(actual.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(expected.len().min(actual.len()));
    let line = expected[..at.min(expected.len())].matches('\n').count() + 1;
    format!(
        "DIFFERS at byte {at} (line {line}); {} vs {} bytes",
        expected.len(),
        actual.len()
    )
}

fn roundtrip(kind: &str, cfg: &Config, files: &[String]) {
    for file in files {
        let original = std::fs::read_to_string(file).expect("read");
        let name = std::path::Path::new(file)
            .file_name()
            .unwrap()
            .to_string_lossy();
        println!("\n## {name} ({kind}, {} bytes)", original.len());
        for approach in APPROACHES {
            let (added, rec) = match add(approach, kind, cfg, &original) {
                Ok(r) => r,
                Err(e) => {
                    println!("{approach:12} add failed: {e}");
                    continue;
                }
            };
            let other_bytes_kept = compare(
                &original,
                &remove("splice", kind, &added, &rec).unwrap_or_default(),
            );
            let (twice, _) = add(approach, kind, cfg, &added).unwrap();
            let idempotent = compare(&added, &twice);
            let back = compare(&original, &remove(approach, kind, &added, &rec).unwrap());
            let no_marker = Record {
                disabled: true,
                ..rec.clone()
            };
            let back_no_marker = compare(
                &original,
                &remove(approach, kind, &added, &no_marker).unwrap(),
            );
            let cc_normal = if stringify(&added) == added {
                "yes"
            } else {
                "no"
            };
            // Claude Code rewrites the file between Connect and Disconnect.
            let cc_back = compare(
                &stringify(&original),
                &remove(approach, kind, &stringify(&added), &rec).unwrap(),
            );
            println!("{approach:12} add+remove: {back}");
            println!("{:12} add+remove without marker: {back_no_marker}", "");
            println!("{:12} add twice: {idempotent}", "");
            println!(
                "{:12} added file already in JSON.stringify form: {cc_normal}",
                ""
            );
            println!(
                "{:12} add, Claude rewrite, remove vs stringify(original): {cc_back}",
                ""
            );
            println!(
                "{:12} marker: {} created, {} interiors, status line raw kept: {}",
                "",
                rec.created.len(),
                rec.interiors.len(),
                rec.statusline_raw.is_some()
            );
            let _ = other_bytes_kept;
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |args: &mut Vec<String>, name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        Some(args.remove(i))
    };
    let switch = |args: &mut Vec<String>, name: &str| -> bool {
        args.iter()
            .position(|a| a == name)
            .map(|i| args.remove(i))
            .is_some()
    };
    if args.is_empty() {
        eprintln!("usage: see the comment at the top of src/main.rs");
        return ExitCode::from(2);
    }
    let command = args.remove(0);
    let kind = flag(&mut args, "--kind").unwrap_or_else(|| "settings".into());
    let approach = flag(&mut args, "--approach").unwrap_or_else(|| "splice".into());
    let events = flag(&mut args, "--events")
        .map(|e| e.split(',').map(str::to_owned).collect())
        .unwrap_or_else(|| ALL_EVENTS.iter().map(|&e| e.to_owned()).collect());
    let cfg = Config {
        // A placeholder home: the probe never needs a real one unless it is given.
        home: flag(&mut args, "--home").unwrap_or_else(|| "/Users/nakama-probe".into()),
        exec_form: switch(&mut args, "--exec-form"),
        sync: switch(&mut args, "--sync"),
        events,
    };
    match command.as_str() {
        "roundtrip" => roundtrip(&kind, &cfg, &args),
        "add" => {
            let [input, output, record] = &args[..] else {
                return ExitCode::from(2);
            };
            let (text, rec) = add(
                &approach,
                &kind,
                &cfg,
                &std::fs::read_to_string(input).unwrap(),
            )
            .unwrap();
            std::fs::write(output, text).unwrap();
            std::fs::write(
                record,
                serde_json::to_string_pretty(&rec.to_json()).unwrap(),
            )
            .unwrap();
        }
        "remove" => {
            let [input, output, record] = &args[..] else {
                return ExitCode::from(2);
            };
            let rec = Record::from_json(
                &serde_json::from_str(&std::fs::read_to_string(record).unwrap()).unwrap(),
            );
            let text = remove(
                &approach,
                &kind,
                &std::fs::read_to_string(input).unwrap(),
                &rec,
            )
            .unwrap();
            std::fs::write(output, text).unwrap();
        }
        "stringify" => {
            let [input, output] = &args[..] else {
                return ExitCode::from(2);
            };
            std::fs::write(output, stringify(&std::fs::read_to_string(input).unwrap())).unwrap();
        }
        other => {
            eprintln!("unknown command {other}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
