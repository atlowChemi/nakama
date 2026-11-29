//! A deterministic fuzz test: generated documents in many layouts (indent units, CRLF, compact,
//! inline containers, `[ ]` and two-line empty containers, escapes, non-ASCII, deep nesting, with
//! and without a final newline, with and without existing hooks). For each one:
//!
//! - the parser agrees with `serde_json`;
//! - the hooks plan connects idempotently, adds only Nakama's entries, and disconnects to the
//!   original bytes, also after a Claude Code rewrite (Q38);
//! - a generic insert, append or ensure at a random container, then removing it, gives back the
//!   original bytes.
//!
//! Fixed seed, fixed case count, no time limit.

use serde_json::{Value, json};

use super::plan::{EVENTS, connect_hooks, disconnect_hooks, strip_nakama};
use super::{claude_code_rewrite, collapse_filled, doc, stored};
use crate::installer::json_edit::{Container, EditMarker, JsonPath};

const SEED: u64 = 0x6e61_6b61_6d61_2101;
const CASES: usize = 400;

/// `SplitMix64`: tiny, deterministic, good enough to pick shapes.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap()
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// A generated value. Keys and scalars are raw JSON literals.
enum Gen {
    Scalar(String),
    Object(Vec<(String, Gen)>, Shape),
    Array(Vec<Gen>, Shape),
}

/// How a container is written: multi-line or inline, and for an empty one, what is inside.
#[derive(Clone, Copy)]
struct Shape {
    multiline: bool,
    empty_interior: usize,
}

const STRING_PIECES: &[&str] = &[
    "plain",
    "<string>",
    "\\\"q\\\"",
    "\\\\",
    "\\/",
    "\\u00e9",
    "\\u2192",
    "\\ud83d\\ude00",
    "\\n\\t",
    "é",
    "—",
    "✓",
    "😀",
    " $PWD | jq '.x' ",
    "/.nakama/bin/nakama-hook",
];
const KEYS: &[&str] = &[
    "a",
    "b",
    "model",
    "env",
    "statusLine",
    "mcpServers",
    "é",
    "x y",
    "\\u0061b",
    "😀",
    "Stop",
    "",
];
const NUMBERS: &[&str] = &["0", "-1", "3.25", "1e10", "-0.5E-3", "123456789", "5"];

struct Layout {
    unit: &'static str,
    newline: &'static str,
    colon: &'static str,
    comma: &'static str,
    compact: bool,
}

fn string(rng: &mut Rng) -> String {
    let pieces: String = (0..rng.below(4))
        .map(|_| *rng.pick(STRING_PIECES))
        .collect();
    format!("\"{pieces}\"")
}

fn shape(rng: &mut Rng, layout: &Layout) -> Shape {
    Shape {
        multiline: !layout.compact && rng.chance(75),
        empty_interior: rng.below(4),
    }
}

fn scalar(rng: &mut Rng) -> Gen {
    Gen::Scalar(match rng.below(6) {
        0 | 1 => string(rng),
        2 | 3 => (*rng.pick(NUMBERS)).to_owned(),
        4 => (*rng.pick(&["true", "false"])).to_owned(),
        _ => "null".to_owned(),
    })
}

fn value(rng: &mut Rng, layout: &Layout, depth: usize) -> Gen {
    let max_depth = if rng.chance(3) { 40 } else { 5 };
    if depth >= max_depth || rng.chance(45) {
        return scalar(rng);
    }
    if rng.chance(55) {
        object(rng, layout, depth, &[])
    } else {
        let len = rng.below(4);
        let elements = (0..len).map(|_| value(rng, layout, depth + 1)).collect();
        Gen::Array(elements, shape(rng, layout))
    }
}

/// An object with up to four random members, keys unique by their decoded name, plus `extra`.
fn object(rng: &mut Rng, layout: &Layout, depth: usize, reserved: &[&str]) -> Gen {
    let mut members = Vec::new();
    let mut names: Vec<String> = reserved.iter().map(|&k| k.to_owned()).collect();
    for _ in 0..rng.below(5) {
        let key = *rng.pick(KEYS);
        let (name, _) = super::super::parse::decode_string(key);
        if names.contains(&name) {
            continue;
        }
        names.push(name);
        members.push((format!("\"{key}\""), value(rng, layout, depth + 1)));
    }
    Gen::Object(members, shape(rng, layout))
}

/// A `hooks` object with some events, each empty in some form or holding the user's groups.
fn hooks(rng: &mut Rng, layout: &Layout) -> Gen {
    let mut events = Vec::new();
    for event in EVENTS {
        if !rng.chance(30) {
            continue;
        }
        let groups = (0..rng.below(3))
            .map(|i| {
                let handler = Gen::Object(
                    vec![
                        ("\"type\"".to_owned(), Gen::Scalar("\"command\"".to_owned())),
                        (
                            "\"command\"".to_owned(),
                            Gen::Scalar(format!("\"<user-{i}> \\u2192 é\"")),
                        ),
                    ],
                    shape(rng, layout),
                );
                let mut members = Vec::new();
                if rng.chance(50) {
                    members.push(("\"matcher\"".to_owned(), Gen::Scalar("\"Bash\"".to_owned())));
                }
                members.push((
                    "\"hooks\"".to_owned(),
                    Gen::Array(vec![handler], shape(rng, layout)),
                ));
                Gen::Object(members, shape(rng, layout))
            })
            .collect();
        events.push((
            format!("\"{event}\""),
            Gen::Array(groups, shape(rng, layout)),
        ));
    }
    Gen::Object(events, shape(rng, layout))
}

/// A container's children: keys (for an object) and values.
type Children<'a> = Vec<(Option<&'a str>, &'a Gen)>;

fn write(node: &Gen, layout: &Layout, indent: &str, out: &mut String) {
    let (open, close, children, shape): (char, char, Children<'_>, Shape) = match node {
        Gen::Scalar(raw) => {
            out.push_str(raw);
            return;
        }
        Gen::Object(members, shape) => (
            '{',
            '}',
            members.iter().map(|(k, v)| (Some(k.as_str()), v)).collect(),
            *shape,
        ),
        Gen::Array(elements, shape) => (
            '[',
            ']',
            elements.iter().map(|e| (None, e)).collect(),
            *shape,
        ),
    };
    out.push(open);
    let inner = format!("{indent}{}", layout.unit);
    if children.is_empty() {
        match shape.empty_interior {
            0 | 1 => {}
            2 => out.push(' '),
            _ if layout.compact => {}
            _ => {
                out.push_str(layout.newline);
                out.push_str(if shape.multiline { indent } else { &inner });
            }
        }
    }
    for (i, (key, child)) in children.iter().enumerate() {
        if shape.multiline {
            if i > 0 {
                out.push(',');
            }
            out.push_str(layout.newline);
            out.push_str(&inner);
        } else if i > 0 {
            out.push_str(layout.comma);
        }
        if let Some(key) = key {
            out.push_str(key);
            out.push_str(layout.colon);
        }
        write(child, layout, &inner, out);
    }
    if shape.multiline && !children.is_empty() {
        out.push_str(layout.newline);
        out.push_str(indent);
    }
    out.push(close);
}

fn document(rng: &mut Rng) -> String {
    let layout = Layout {
        unit: rng.pick(&["  ", "    ", "\t", " "]),
        newline: rng.pick(&["\n", "\n", "\r\n"]),
        colon: rng.pick(&[": ", ": ", ":", " : "]),
        comma: rng.pick(&[", ", ","]),
        compact: rng.chance(15),
    };
    let with_hooks = rng.chance(60);
    let mut root = object(rng, &layout, 0, &["hooks"]);
    if with_hooks && let Gen::Object(members, _) = &mut root {
        let at = rng.below(members.len() + 1);
        members.insert(at, ("\"hooks\"".to_owned(), hooks(rng, &layout)));
    }
    if !layout.compact
        && let Gen::Object(_, shape) = &mut root
    {
        shape.multiline = true;
    }
    let mut out = String::new();
    write(&root, &layout, "", &mut out);
    if rng.chance(60) {
        out.push_str(layout.newline);
    }
    out
}

/// Every container in `value`, as paths.
fn containers(value: &Value, path: &JsonPath, out: &mut Vec<(JsonPath, Container, usize)>) {
    match value {
        Value::Object(members) => {
            out.push((path.clone(), Container::Object, members.len()));
            for (key, child) in members {
                containers(child, &path.key(key), out);
            }
        }
        Value::Array(elements) => {
            out.push((path.clone(), Container::Array, elements.len()));
            for (i, child) in elements.iter().enumerate() {
                containers(child, &path.index(i), out);
            }
        }
        _ => {}
    }
}

fn check_hooks_plan(original: &str, rng: &mut Rng, case: usize) {
    let exec_form = rng.chance(50);
    let mut marker = EditMarker::default();
    let mut connected = doc(original);
    connect_hooks(&mut connected, &mut marker, exec_form)
        .unwrap_or_else(|e| panic!("case {case}: {e}\n{original}"));
    let connected = connected.into_string();

    // Only Nakama's entries were added.
    let mut value: Value = serde_json::from_str(&connected).unwrap();
    strip_nakama(&mut value, &marker);
    assert_eq!(
        value,
        serde_json::from_str::<Value>(original).unwrap(),
        "case {case}: Connect changed something else\n{original}\n{connected}"
    );

    let mut again = doc(&connected);
    let mut marker_again = stored(&marker);
    connect_hooks(&mut again, &mut marker_again, exec_form).unwrap();
    assert_eq!(again.as_str(), connected, "case {case}: not idempotent");

    let mut disconnected = doc(&connected);
    disconnect_hooks(&mut disconnected, &stored(&marker)).unwrap();
    assert_eq!(
        disconnected.as_str(),
        original,
        "case {case}: not byte-identical\n{connected}"
    );

    // Q38: after a Claude Code rewrite, only Nakama's entries go.
    let rewritten = claude_code_rewrite(&connected);
    let mut disconnected = doc(&rewritten);
    disconnect_hooks(&mut disconnected, &marker).unwrap();
    let mut expected: Value = serde_json::from_str(&rewritten).unwrap();
    strip_nakama(&mut expected, &marker);
    let expected = format!("{}\n", serde_json::to_string_pretty(&expected).unwrap());
    assert_eq!(
        collapse_filled(disconnected.as_str(), &marker),
        expected,
        "case {case}: Q38\n{rewritten}"
    );
}

fn check_generic_edit(original: &str, rng: &mut Rng, case: usize) {
    let value: Value = serde_json::from_str(original).unwrap();
    let mut all = Vec::new();
    containers(&value, &JsonPath::root(), &mut all);
    let (path, kind, len) = rng.pick(&all).clone();
    let entries = [
        json!("é → \u{1F600}"),
        json!(42),
        json!({"hooks": [{"type": "command", "command": "x", "args": ["a"]}]}),
        json!([]),
        json!({}),
        json!([[1], {"a": {}}]),
    ];
    let entry = rng.pick(&entries);
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    match kind {
        Container::Object if rng.chance(50) => {
            let key = "__nakama";
            d.insert_member(&path, key, entry, &mut marker).unwrap();
            d.remove(&path.key(key), &marker).unwrap();
        }
        Container::Object => {
            let created = d
                .ensure(&path, "__nakama", Container::Array, &mut marker)
                .unwrap();
            d.append(&created, entry, &mut marker).unwrap();
            d.append(&created, entry, &mut marker).unwrap();
            let removed = d
                .remove_elements_where(&created, |_| true, &marker)
                .unwrap();
            assert_eq!(removed, 2);
            d.prune_created(&stored(&marker)).unwrap();
        }
        Container::Array => {
            let added = d.append(&path, entry, &mut marker).unwrap();
            assert_eq!(added, path.index(len), "case {case}");
            d.remove(&added, &marker).unwrap();
        }
    }
    assert_eq!(d.as_str(), original, "case {case}: generic edit at {path}");
}

#[test]
fn generated_documents_round_trip() {
    let mut rng = Rng(SEED);
    let mut with_crlf = 0;
    let mut compact = 0;
    for case in 0..CASES {
        let original = document(&mut rng);
        assert!(
            serde_json::from_str::<Value>(&original).is_ok(),
            "case {case}: generator wrote invalid JSON\n{original}"
        );
        doc(&original);
        with_crlf += usize::from(original.contains("\r\n"));
        compact += usize::from(!original.trim_end().contains('\n'));
        check_hooks_plan(&original, &mut rng, case);
        check_generic_edit(&original, &mut rng, case);
    }
    assert!(
        with_crlf > CASES / 10 && compact > CASES / 20,
        "{with_crlf} {compact}"
    );
}
