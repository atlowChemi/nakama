//! Disconnect never discards a change the user made after Connect.

use serde_json::{Value, json};

use super::plan::{
    connect_hooks, connect_settings, disconnect_hooks, disconnect_settings, wrapped_statusline,
};
use super::{doc, stored};
use crate::installer::json_edit::{EditMarker, JsonPath};

const ORIGINAL: &str =
    "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"A\"\n  }\n}\n";

fn command(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap()["statusLine"]["command"].clone()
}

/// The user sets a new status line after Connect (say with `/statusline`); a repair wraps it
/// again; Disconnect gives back the user's new command, not the one from before Connect.
#[test]
fn status_line_set_after_connect_survives_repair_and_disconnect() {
    let path = JsonPath::keys(["statusLine", "command"]);
    let mut marker = EditMarker::default();
    let mut d = doc(ORIGINAL);
    connect_settings(&mut d, &mut marker, true).unwrap();
    assert_eq!(command(d.as_str()), json!(wrapped_statusline("A")));

    // The user's edit, then a repair (Connect again with the stored marker).
    let mut d = doc(d.as_str());
    d.replace(&path, "B").unwrap();
    let mut marker = stored(&marker);
    connect_settings(&mut d, &mut marker, true).unwrap();
    assert_eq!(command(d.as_str()), json!(wrapped_statusline("B")));

    let mut d = doc(d.as_str());
    disconnect_settings(&mut d, &stored(&marker)).unwrap();
    assert_eq!(d.as_str(), ORIGINAL.replace("\"A\"", "\"B\""));
}

/// The user edits the command inside Nakama's wrapper; Disconnect removes only the wrapper.
#[test]
fn status_line_edited_inside_the_wrapper_survives_disconnect() {
    let path = JsonPath::keys(["statusLine", "command"]);
    let mut marker = EditMarker::default();
    let mut d = doc(ORIGINAL);
    connect_settings(&mut d, &mut marker, true).unwrap();
    d.replace(&path, &wrapped_statusline("C 'quoted'")).unwrap();
    disconnect_settings(&mut d, &marker).unwrap();
    assert_eq!(d.as_str(), ORIGINAL.replace("\"A\"", "\"C 'quoted'\""));
}

/// With no change, the original literal comes back exactly, escapes and all (AC-1).
#[test]
fn unchanged_status_line_comes_back_as_written() {
    let original = ORIGINAL.replace("\"A\"", "\"\\u0041 \\/ \\u2192\"");
    let mut marker = EditMarker::default();
    let mut d = doc(&original);
    connect_settings(&mut d, &mut marker, false).unwrap();
    disconnect_settings(&mut d, &marker).unwrap();
    assert_eq!(d.as_str(), original);
}

/// Nakama created `hooks`; the user then writes their own `"hooks": {"Stop": []}` in its place.
/// Disconnect keeps it: it prunes only the created keys it emptied itself.
#[test]
fn hooks_the_user_wrote_again_are_kept() {
    let original = "{\"a\": 1}";
    let mut marker = EditMarker::default();
    let mut d = doc(original);
    connect_hooks(&mut d, &mut marker, true).unwrap();
    assert!(marker.created.contains(&JsonPath::keys(["hooks"])));
    assert!(marker.created.contains(&JsonPath::keys(["hooks", "Stop"])));

    let mut d = doc(d.as_str());
    d.replace(&JsonPath::keys(["hooks"]), &json!({"Stop": []}))
        .unwrap();
    let users = d.as_str().to_owned();
    disconnect_hooks(&mut d, &marker).unwrap();
    assert_eq!(d.as_str(), users);

    // Without the user's change, the same marker prunes everything Nakama created.
    let mut d = doc(original);
    let mut marker = EditMarker::default();
    connect_hooks(&mut d, &mut marker, true).unwrap();
    let mut d = doc(d.as_str());
    disconnect_hooks(&mut d, &marker).unwrap();
    assert_eq!(d.as_str(), original);
}
