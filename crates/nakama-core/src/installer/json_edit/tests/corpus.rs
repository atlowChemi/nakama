//! The INS-P1 corpus (PRD 05 AC-1): Connect then Disconnect gives back the original bytes, and
//! Connect twice equals Connect once. Special cases follow the fixture README.

use serde_json::Value;

use super::plan::{
    EVENTS, McpError, connect_hooks, connect_mcp, connect_settings, disconnect_hooks,
    disconnect_mcp, disconnect_settings, group, is_nakama_group, is_nakama_handler, strip_nakama,
};
use super::{claude_code_rewrite, collapse_filled, doc, fixture, fixtures, stored};
use crate::installer::json_edit::{Dialect, Document, EditMarker, JsonPath};

const SPECIAL_SETTINGS: &[&str] = &["stale-nakama-path.json", "mixed-group.json"];

/// Every event has exactly one group of Nakama's.
fn assert_connected(text: &str, name: &str) {
    let value: Value = serde_json::from_str(text).unwrap();
    for event in EVENTS {
        let groups = value["hooks"][event].as_array().unwrap();
        let ours = groups.iter().filter(|g| is_nakama_group(g)).count();
        assert_eq!(ours, 1, "{name}: {event} has {ours} Nakama groups");
    }
}

#[test]
fn every_settings_fixture_round_trips() {
    let files = fixtures("settings");
    assert!(files.len() >= 12, "corpus went missing: {}", files.len());
    for (name, original) in files {
        if SPECIAL_SETTINGS.contains(&name.as_str()) {
            continue;
        }
        for exec_form in [true, false] {
            let mut marker = EditMarker::default();
            let mut connected = doc(&original);
            connect_settings(&mut connected, &mut marker, exec_form).unwrap();
            let connected = connected.into_string();
            assert_ne!(connected, original, "{name}: nothing was added");
            assert_connected(&connected, &name);

            // Connect again, on the file as written, with the stored marker: no change at all.
            let mut again = doc(&connected);
            let mut marker_again = stored(&marker);
            connect_settings(&mut again, &mut marker_again, exec_form).unwrap();
            assert_eq!(
                again.as_str(),
                connected,
                "{name}: second Connect changed the file"
            );
            assert_eq!(
                marker_again, marker,
                "{name}: second Connect changed the marker"
            );

            let mut disconnected = doc(&connected);
            disconnect_settings(&mut disconnected, &stored(&marker)).unwrap();
            assert_eq!(
                disconnected.as_str(),
                original,
                "{name} (exec form {exec_form}): not byte-identical after Disconnect"
            );
        }
    }
}

#[test]
fn every_claude_json_fixture_round_trips() {
    let files = fixtures("claude-json");
    assert!(files.len() >= 5, "corpus went missing: {}", files.len());
    for (name, original) in files {
        let mut marker = EditMarker::default();
        let mut connected = doc(&original);
        if name == "nakama-name-taken.json" {
            assert_eq!(
                connect_mcp(&mut connected, &mut marker),
                Err(McpError::NameTaken)
            );
            assert_eq!(connected.as_str(), original, "{name}: refused but edited");
            assert!(marker.is_empty());
            continue;
        }
        connect_mcp(&mut connected, &mut marker).unwrap();
        let connected = connected.into_string();
        let value: Value = serde_json::from_str(&connected).unwrap();
        assert!(is_nakama_handler(&value["mcpServers"]["nakama"]), "{name}");

        let mut again = doc(&connected);
        let mut marker_again = stored(&marker);
        connect_mcp(&mut again, &mut marker_again).unwrap();
        assert_eq!(
            again.as_str(),
            connected,
            "{name}: second Connect changed the file"
        );
        assert_eq!(marker_again, marker);

        let mut disconnected = doc(&connected);
        disconnect_mcp(&mut disconnected, &stored(&marker)).unwrap();
        assert_eq!(
            disconnected.as_str(),
            original,
            "{name}: not byte-identical"
        );
    }
}

/// `~/.claude.json` is `JSON.stringify` output; the entry Nakama adds must be in that form too, so
/// Claude Code's next save does not reformat it.
#[test]
fn mcp_entry_is_added_in_stringify_form() {
    let original = fixture("claude-json", "empty-mcpservers.json");
    let mut connected = doc(&original);
    connect_mcp(&mut connected, &mut EditMarker::default()).unwrap();
    assert!(connected.as_str().ends_with(
        "  \"mcpServers\": {\n    \"nakama\": {\n      \"type\": \"stdio\",\n      \
         \"command\": \"/Users/nakama-test/.nakama/bin/nakama-hook\",\n      \"args\": [\n        \
         \"mcp\"\n      ],\n      \"env\": {}\n    }\n  }\n}"
    ));
}

/// README special case: Connect replaces the stale entry; Disconnect leaves no Nakama entry.
#[test]
fn stale_nakama_entry_is_replaced_then_removed() {
    let original = fixture("settings", "stale-nakama-path.json");
    let mut marker = EditMarker::default();
    let mut connected = doc(&original);
    connect_hooks(&mut connected, &mut marker, true).unwrap();
    let connected = connected.into_string();
    assert!(!connected.contains("/Users/old-name/"), "{connected}");
    assert_connected(&connected, "stale");
    let stop = doc(&connected)
        .value(&JsonPath::keys(["hooks", "Stop"]))
        .unwrap()
        .unwrap();
    assert_eq!(stop, serde_json::json!([group("Stop", true)]));
    // Replaced in place, at the stale group's position and indentation.
    assert!(connected.starts_with(
        "{\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \
         \"type\": \"command\",\n            \"command\": \"/Users/nakama-test/.nakama/bin/nakama-hook\",\n"
    ));

    let mut disconnected = doc(&connected);
    disconnect_hooks(&mut disconnected, &marker).unwrap();
    assert_eq!(
        disconnected.as_str(),
        "{\n  \"hooks\": {\n    \"Stop\": []\n  }\n}\n"
    );
}

/// README special case: a Nakama handler in the user's own group. Connect adds nothing for that
/// event; Disconnect removes only that handler.
#[test]
fn mixed_group_keeps_the_users_handler() {
    let original = fixture("settings", "mixed-group.json");
    let stop = JsonPath::keys(["hooks", "Stop"]);
    let mut marker = EditMarker::default();
    let mut connected = doc(&original);
    connect_hooks(&mut connected, &mut marker, true).unwrap();
    assert_eq!(
        connected.value(&stop).unwrap(),
        doc(&original).value(&stop).unwrap(),
        "Connect touched the mixed group"
    );

    let mut disconnected = doc(connected.as_str());
    disconnect_hooks(&mut disconnected, &marker).unwrap();
    let nakama_handler = ",\n          {\n            \"type\": \"command\",\n            \
                          \"command\": \"'/Users/nakama-probe/.nakama/bin/nakama-hook' Stop\",\n            \
                          \"async\": true\n          }";
    assert!(original.contains(nakama_handler));
    assert_eq!(disconnected.as_str(), original.replace(nakama_handler, ""));
}

/// A hook the user adds after Connect, in an array Nakama also added to, survives Disconnect: the
/// result is the original plus the user's edit (INS-P1).
#[test]
fn user_edit_between_connect_and_disconnect_survives() {
    let user_group = serde_json::json!({"hooks": [{"type": "command", "command": "<later>"}]});
    for name in [
        "user-hooks.json",
        "real-shape.json",
        "tabs-crlf.json",
        "empty-object.json",
    ] {
        let original = fixture("settings", name);
        let mut marker = EditMarker::default();
        let mut edited = doc(&original);
        connect_settings(&mut edited, &mut marker, true).unwrap();
        let stop = JsonPath::keys(["hooks", "Stop"]);
        edited
            .append(&stop, &user_group, &mut EditMarker::default())
            .unwrap();
        disconnect_settings(&mut edited, &marker).unwrap();

        // The same user edit made to the original file.
        let mut expected = doc(&original);
        let mut scaffold = EditMarker::default();
        let hooks = expected
            .ensure(
                &JsonPath::root(),
                "hooks",
                super::super::Container::Object,
                &mut scaffold,
            )
            .unwrap();
        let stop = expected
            .ensure(
                &hooks,
                "Stop",
                super::super::Container::Array,
                &mut scaffold,
            )
            .unwrap();
        expected
            .append(&stop, &user_group, &mut EditMarker::default())
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(edited.as_str()).unwrap(),
            serde_json::from_str::<Value>(expected.as_str()).unwrap(),
            "{name}"
        );
        if !matches!(name, "empty-object.json") {
            // Where Stop already existed, the bytes match too.
            assert_eq!(edited.as_str(), expected.as_str(), "{name}");
        }
    }
}

/// Q38: Claude Code rewrites the file between Connect and Disconnect (`JSON.stringify` plus a final
/// newline, keys reordered). Disconnect gives back that file with only Nakama's entries removed;
/// a container Nakama filled may keep its original two-line empty form.
#[test]
fn disconnect_after_claude_code_rewrite_removes_only_nakamas_entries() {
    let mut cases: Vec<(String, String, bool)> = fixtures("settings")
        .into_iter()
        .filter(|(name, _)| !SPECIAL_SETTINGS.contains(&name.as_str()))
        .map(|(name, text)| (format!("settings/{name}"), text, true))
        .collect();
    cases.extend(
        fixtures("claude-json")
            .into_iter()
            .filter(|(name, _)| name != "nakama-name-taken.json")
            .map(|(name, text)| (format!("claude-json/{name}"), text, false)),
    );
    let mut multi_line_seen = false;
    for (name, original, settings) in cases {
        let mut marker = EditMarker::default();
        let mut connected = doc(&original);
        if settings {
            connect_hooks(&mut connected, &mut marker, true).unwrap();
        } else {
            connect_mcp(&mut connected, &mut marker).unwrap();
        }
        let rewritten = claude_code_rewrite(connected.as_str());
        assert_ne!(
            rewritten,
            connected.as_str(),
            "{name}: the rewrite changed nothing"
        );

        let mut disconnected = doc(&rewritten);
        if settings {
            disconnect_hooks(&mut disconnected, &marker).unwrap();
        } else {
            disconnect_mcp(&mut disconnected, &marker).unwrap();
        }
        let mut expected: Value = serde_json::from_str(&rewritten).unwrap();
        strip_nakama(&mut expected, &marker);
        let expected = format!("{}\n", serde_json::to_string_pretty(&expected).unwrap());

        if marker.filled.iter().all(|f| f.interior.is_empty()) {
            assert_eq!(disconnected.as_str(), expected, "{name}");
        } else {
            multi_line_seen = true;
            assert_eq!(
                collapse_filled(disconnected.as_str(), &marker),
                expected,
                "{name}"
            );
        }
    }
    assert!(
        multi_line_seen,
        "real-shape's two-line arrays were not exercised"
    );
}

/// After a rewrite and a second Connect, Disconnect still finds only Nakama's entries.
#[test]
fn reconnect_after_rewrite_is_idempotent() {
    let original = fixture("settings", "real-shape.json");
    let mut marker = EditMarker::default();
    let mut connected = doc(&original);
    connect_hooks(&mut connected, &mut marker, true).unwrap();
    let rewritten = claude_code_rewrite(connected.as_str());
    let mut again = doc(&rewritten);
    connect_hooks(&mut again, &mut marker, true).unwrap();
    assert_eq!(again.as_str(), rewritten);
}

#[test]
fn parse_refuses_before_any_edit() {
    let error = Document::parse("{\n  \"hooks\": {}, // mine\n}\n", Dialect::Json).unwrap_err();
    assert!(error.is_jsonc(), "{error}");
}
