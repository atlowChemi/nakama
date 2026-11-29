//! Unusual formatting survives, and new entries are written in the file's own style.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::plan::{connect_hooks, connect_settings, disconnect_settings};
use super::{doc, fixture};
use crate::installer::json_edit::{
    Container, Dialect, Document, EditError, EditMarker, JsonPath, ParseErrorKind,
};

fn connected(name: &str) -> String {
    let mut d = doc(&fixture("settings", name));
    connect_settings(&mut d, &mut EditMarker::default(), true).unwrap();
    d.into_string()
}

#[test]
fn tabs_and_crlf_are_kept_for_new_lines() {
    let text = connected("tabs-crlf.json");
    assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
    for line in text.split("\r\n") {
        assert!(!line.starts_with(' '), "space-indented line {line:?}");
    }
    assert!(text.contains(
        "\t\t\"Stop\": [\r\n\t\t\t{\r\n\t\t\t\t\"hooks\": [\r\n\t\t\t\t\t{\r\n\t\t\t\t\t\t\"type\": \"command\","
    ));
    assert!(text.ends_with("\t}\r\n}\r\n"));
}

#[test]
fn four_space_indent_is_kept_for_new_lines() {
    let text = connected("four-spaces.json");
    for line in text.lines() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        assert_eq!(indent % 4, 0, "line {line:?}");
    }
    assert!(text.contains("\n        \"Stop\": [\n            {\n                \"hooks\": [\n"));
}

#[test]
fn compact_file_stays_on_one_line() {
    let text = connected("compact.json");
    assert!(!text.contains('\n'), "{text}");
    assert!(!text.contains(": ") && !text.contains(", "), "{text}");
    assert!(text.starts_with(
        "{\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"/Users/nakama-test/.nakama/bin/nakama-hook\",\"args\":[\"Stop\"]}]}],\"SessionStart\":["
    ));
}

#[test]
fn inline_arrays_get_inline_entries() {
    let text = connected("inline-arrays.json");
    let pre_tool_use = text.lines().find(|l| l.contains("\"PreToolUse\"")).unwrap();
    assert!(
        pre_tool_use.starts_with("    \"PreToolUse\": [{ \"matcher\": \"Bash\"")
            && pre_tool_use.ends_with(
                "}] }, {\"hooks\": [{\"type\": \"command\", \"command\": \"/Users/nakama-test/.nakama/bin/nakama-hook\", \"args\": [\"PreToolUse\"], \"async\": true}]}],"
            ),
        "{pre_tool_use}"
    );
    // An empty array in a multi-line object opens up: `[]` and `[ ]` alike.
    assert!(text.contains("    \"Stop\": [\n      {\n"));
    assert!(text.contains("    \"Notification\": [\n      {\n"));
}

#[test]
fn missing_final_newline_stays_missing() {
    for name in ["real-shape.json", "empty-object-no-final-newline.json"] {
        let text = connected(name);
        assert!(text.ends_with('}'), "{name}");
    }
    assert!(connected("empty-object.json").ends_with("}\n"));
}

#[test]
fn two_line_empty_arrays_are_filled_and_restored() {
    let original = fixture("settings", "real-shape.json");
    let mut marker = EditMarker::default();
    let mut d = doc(&original);
    connect_hooks(&mut d, &mut marker, true).unwrap();
    assert!(d.as_str().contains(
        "    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\","
    ));
    assert_eq!(
        marker.interior(&JsonPath::keys(["hooks", "Stop"])),
        Some("\n    ")
    );
}

#[test]
fn empty_object_gets_pretty_entries() {
    let text = connected("empty-object-no-final-newline.json");
    assert!(
        text.starts_with("{\n  \"hooks\": {\n    \"SessionStart\": [\n      {\n"),
        "{text}"
    );
}

#[test]
fn escaped_keys_are_found_by_their_decoded_name() {
    let original = "{\n  \"hoo\\u006bs\": {\n    \"St\\u006fp\": []\n  }\n}";
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    let hooks = d
        .ensure(&JsonPath::root(), "hooks", Container::Object, &mut marker)
        .unwrap();
    let stop = d
        .ensure(&hooks, "Stop", Container::Array, &mut marker)
        .unwrap();
    d.append(&stop, &json!({"hooks": []}), &mut marker).unwrap();
    assert!(marker.created.is_empty(), "matched the escaped keys");
    assert!(
        d.as_str()
            .contains("\"St\\u006fp\": [\n      {\n        \"hooks\": []\n      }\n    ]")
    );
    d.remove(&stop.index(0), &marker).unwrap();
    assert_eq!(d.as_str(), original);
}

#[test]
fn unicode_around_edits_is_untouched() {
    let original = "{\"é\":\"😀 — ✓\",\"\\ud83d\\ude00\":[\"\\u00e9\"],\"z\":{}}";
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    d.insert_member(&JsonPath::keys(["z"]), "nakama", "→ ü", &mut marker)
        .unwrap();
    d.append(&JsonPath::keys(["😀"]), &"ok", &mut marker)
        .unwrap();
    assert_eq!(
        d.as_str(),
        "{\"é\":\"😀 — ✓\",\"\\ud83d\\ude00\":[\"\\u00e9\",\"ok\"],\"z\":{\"nakama\":\"→ ü\"}}"
    );
    d.remove(&JsonPath::keys(["z", "nakama"]), &marker).unwrap();
    d.remove(&JsonPath::keys(["😀"]).index(1), &marker).unwrap();
    assert_eq!(d.as_str(), original);
}

#[test]
fn deep_nesting_round_trips() {
    let depth = 120;
    let mut original = String::new();
    for level in 0..depth {
        write!(original, "{{\n{}\"k\": ", "  ".repeat(level + 1)).unwrap();
    }
    original.push_str("[]");
    for level in (0..depth).rev() {
        write!(original, "\n{}}}", "  ".repeat(level)).unwrap();
    }
    let deepest = JsonPath::keys(std::iter::repeat_n("k", depth));
    let mut marker = EditMarker::default();
    let mut d = doc(&original);
    d.append(&deepest, &json!({"a": [1, 2]}), &mut marker)
        .unwrap();
    let indent = "  ".repeat(depth + 1);
    assert!(
        d.as_str()
            .contains(&format!("\"k\": [\n{indent}{{\n{indent}  \"a\": [\n"))
    );
    d.remove(&deepest.index(0), &marker).unwrap();
    assert_eq!(d.as_str(), original);

    // The same limit as serde_json: whatever the editor accepts, `value` can read.
    for levels in [127, 128, 129, 130] {
        let nested = format!("{}{}", "[".repeat(levels), "]".repeat(levels));
        let ours = Document::parse(nested.as_str(), Dialect::Json);
        let serde = serde_json::from_str::<Value>(&nested);
        assert_eq!(ours.is_ok(), serde.is_ok(), "{levels} levels");
        if let Err(error) = ours {
            assert_eq!(error.kind, ParseErrorKind::TooDeep);
        }
    }
    let at_limit = format!("{}{}", "[".repeat(127), "]".repeat(127));
    assert!(Document::parse(at_limit, Dialect::Json).is_ok());
}

#[test]
fn replace_renders_in_place_and_back() {
    #[derive(serde::Serialize)]
    struct Handler {
        r#type: &'static str,
        command: &'static str,
    }
    #[derive(serde::Serialize)]
    struct Group {
        hooks: [Handler; 1],
    }
    let original = fixture("settings", "four-spaces.json");
    let path = JsonPath::keys(["hooks", "SessionStart"]).index(0);
    let mut d = doc(&original);
    let before = d.value(&path).unwrap().unwrap();
    let mut replacement = before.clone();
    replacement["hooks"][0]["command"] = Value::from("<other>");
    replacement["hooks"][0]["timeout"] = Value::from(5);
    d.replace(&path, &replacement).unwrap();
    assert!(d.as_str().contains(
        "            {\n                \"hooks\": [\n                    {\n                        \"command\": \"<other>\",\n"
    ));
    assert_eq!(d.value(&path).unwrap().unwrap(), replacement);

    let back = Group {
        hooks: [Handler {
            r#type: "command",
            command: "<user-script>",
        }],
    };
    d.replace(&path, &back).unwrap();
    assert_eq!(d.as_str(), original);
}

#[test]
fn replaced_status_line_comes_back_with_its_escapes() {
    let original = fixture("settings", "escapes-and-unicode.json");
    let command = JsonPath::keys(["statusLine", "command"]);
    let raw = doc(&original).raw(&command).unwrap().unwrap().to_owned();
    assert!(raw.contains("\\u2192") && raw.contains("\\/"));
    let mut marker = EditMarker::default();
    let mut d = doc(&original);
    connect_settings(&mut d, &mut marker, false).unwrap();
    assert_ne!(d.raw(&command).unwrap().unwrap(), raw);
    // Rewrapping Nakama's own value (a repair) keeps the recorded original.
    d.replace_keeping_original(&command, "x", &mut marker)
        .unwrap();
    assert_eq!(marker.replaced_at(&command).unwrap().original, raw);
    let mut d = doc(&original);
    connect_settings(&mut d, &mut marker, false).unwrap();
    disconnect_settings(&mut d, &marker).unwrap();
    assert_eq!(d.as_str(), original);
}

#[test]
fn edit_errors_change_nothing() {
    let original = "{\"hooks\": \"none\", \"a\": 1, \"a\": 2, \"list\": []}";
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    let root = JsonPath::root();
    assert_eq!(
        d.ensure(&root, "hooks", Container::Object, &mut marker),
        Err(EditError::WrongType {
            path: JsonPath::keys(["hooks"]),
            expected: Container::Object
        })
    );
    assert_eq!(
        d.value(&JsonPath::keys(["a"])),
        Err(EditError::DuplicateKey {
            path: JsonPath::keys(["a"])
        })
    );
    assert_eq!(
        d.insert_member(&root, "list", &1, &mut marker),
        Err(EditError::AlreadyExists {
            path: JsonPath::keys(["list"])
        })
    );
    assert_eq!(
        d.append(&JsonPath::keys(["missing"]), &1, &mut marker),
        Err(EditError::NotFound {
            path: JsonPath::keys(["missing"])
        })
    );
    assert_eq!(
        d.insert_member(&JsonPath::keys(["list"]), "x", &1, &mut marker),
        Err(EditError::WrongType {
            path: JsonPath::keys(["list"]),
            expected: Container::Object
        })
    );
    assert_eq!(d.remove(&root, &marker), Err(EditError::RootPath));
    assert_eq!(d.remove(&JsonPath::keys(["nope"]), &marker), Ok(false));
    assert_eq!(d.as_str(), original);
    assert!(marker.is_empty());
}

#[test]
fn marker_format_is_stable() {
    let mut marker = EditMarker::default();
    let mut d = doc("{\n  \"hooks\": {\n    \"Stop\": [\n    ]\n  },\n  \"cmd\": \"a\\u0062\"\n}");
    let hooks = JsonPath::keys(["hooks"]);
    let new = d
        .ensure(&hooks, "New", Container::Array, &mut marker)
        .unwrap();
    d.append(&new, &1, &mut marker).unwrap();
    d.append(&hooks.key("Stop"), &1, &mut marker).unwrap();
    d.replace_keeping_original(&JsonPath::keys(["cmd"]), "c", &mut marker)
        .unwrap();
    d.append(&new, &2, &mut marker).unwrap();
    assert_eq!(
        serde_json::to_value(&marker).unwrap(),
        json!({
            "created": [["hooks", "New"]],
            "filled": [
                {"path": ["hooks", "New"], "interior": ""},
                {"path": ["hooks", "Stop"], "interior": "\n    "},
            ],
            "replaced": [{"path": ["cmd"], "original": "\"a\\u0062\"", "written": "\"c\""}],
        })
    );
    assert_eq!(serde_json::to_string(&EditMarker::default()).unwrap(), "{}");
    let with_index: JsonPath = serde_json::from_str("[\"hooks\", \"Stop\", 0]").unwrap();
    assert_eq!(with_index, JsonPath::keys(["hooks", "Stop"]).index(0));
    assert_eq!(with_index.to_string(), "/hooks/Stop/0");
}

/// `JSON.parse` keeps a lone surrogate escape and so does the parser; `serde_json` cannot hold one,
/// so such a value is unreadable, but it never stops Nakama's entries from being found or removed.
#[test]
fn lone_surrogates_are_kept_and_skipped() {
    let original = "{\"\\ud800\": 1, \"list\": [\"\\udc00\", 2]}";
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    assert_eq!(
        d.value(&JsonPath::keys(["list"])),
        Err(EditError::Unreadable {
            path: JsonPath::keys(["list"])
        })
    );
    let list = JsonPath::keys(["list"]);
    d.append(&list, &json!({"nakama": true}), &mut marker)
        .unwrap();
    let removed = d
        .remove_elements_where(&list, |v| v.get("nakama").is_some(), &marker)
        .unwrap();
    assert_eq!(removed, 1);
    assert_eq!(d.as_str(), original);
    // The key `"\ud800"` shows as U+FFFD but is not that key: a real U+FFFD key is free, and once
    // there, it is found without a duplicate-key error.
    let replacement = JsonPath::keys(["\u{fffd}"]);
    d.insert_member(&JsonPath::root(), "\u{fffd}", &2, &mut marker)
        .unwrap();
    assert_eq!(d.value(&replacement), Ok(Some(json!(2))));
    assert!(d.remove(&replacement, &marker).unwrap());
    assert_eq!(d.as_str(), original);
    let both = doc("{\"\\ud800\": 1, \"\u{fffd}\": 2}");
    assert_eq!(both.value(&replacement), Ok(Some(json!(2))));
}

/// A file that mixes line endings gets, at each edit, the one used on the line before it.
#[test]
fn mixed_line_endings_follow_the_edit_point() {
    let original = "{\n  \"a\": [\r\n    1\r\n  ],\r\n  \"b\": {}\r\n}\r\n";
    let bare_lf = |text: &str| text.matches('\n').count() - text.matches("\r\n").count();
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    d.append(&JsonPath::keys(["a"]), &json!({"x": [1]}), &mut marker)
        .unwrap();
    d.insert_member(&JsonPath::keys(["b"]), "y", &json!([2]), &mut marker)
        .unwrap();
    assert_eq!(bare_lf(d.as_str()), 1, "{:?}", d.as_str());
    assert!(
        d.as_str()
            .contains("    1,\r\n    {\r\n      \"x\": [\r\n        1\r\n      ]\r\n    }\r\n  ]")
    );
    d.remove(&JsonPath::keys(["b", "y"]), &marker).unwrap();
    d.remove(&JsonPath::keys(["a"]).index(1), &marker).unwrap();
    assert_eq!(d.as_str(), original);
}
