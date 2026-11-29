//! Test plans built on the editor: Nakama's hook groups and wrapped status line in `settings.json`,
//! and its MCP entry in `~/.claude.json`, with the tagging rules INS-P1 settled. The real entries
//! and targets are INS-2's; these stand in for them so the corpus can prove AC-1.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::super::{Container, Document, EditError, EditMarker, JsonPath, Segment};

/// The hook events of the INS-P1 plan.
pub const EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "StopFailure",
    "SessionEnd",
    "Elicitation",
    "ElicitationResult",
    "PostToolBatch",
    "PostCompact",
    "SubagentStart",
    "SubagentStop",
];

const HOME: &str = "/Users/nakama-test";
const GUARD_TAIL: &str = "/.nakama/bin/nakama-hook";
const FORWARDER_TAIL: &str = "/.nakama/bin/nakama-statusline";

#[derive(Serialize)]
struct Handler {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    args: Option<Vec<String>>,
    #[serde(rename = "async", skip_serializing_if = "std::ops::Not::not")]
    run_async: bool,
}

#[derive(Serialize)]
pub struct Group {
    hooks: Vec<Handler>,
}

/// Nakama's group for `event`, in exec form (Q35) or as a shell command line.
pub fn group(event: &str, exec_form: bool) -> Group {
    let guard = format!("{HOME}{GUARD_TAIL}");
    let (command, args) = if exec_form {
        (guard, Some(vec![event.to_owned()]))
    } else {
        (format!("{} {event}", sh_quote(&guard)), None)
    };
    Group {
        hooks: vec![Handler {
            kind: "command",
            command,
            args,
            run_async: !matches!(
                event,
                "PermissionRequest" | "Stop" | "StopFailure" | "SessionEnd"
            ),
        }],
    }
}

#[derive(Serialize)]
struct StatusLine {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
}

#[derive(Serialize)]
struct McpEntry {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

fn mcp_entry() -> McpEntry {
    McpEntry {
        kind: "stdio",
        command: format!("{HOME}{GUARD_TAIL}"),
        args: vec!["mcp".to_owned()],
        env: BTreeMap::new(),
    }
}

pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A shell command line's first word, unquoted, and the rest.
fn first_word(cmd: &str) -> (String, &str) {
    let mut word = String::new();
    let mut in_single = false;
    let mut chars = cmd.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' => in_single = !in_single,
            '\\' if !in_single => {
                if let Some((_, next)) = chars.next() {
                    word.push(next);
                }
            }
            ' ' | '\t' if !in_single => return (word, cmd[i..].trim_start()),
            _ => word.push(c),
        }
    }
    (word, "")
}

pub fn is_nakama_handler(handler: &Value) -> bool {
    let Some(cmd) = handler["command"].as_str() else {
        return false;
    };
    if handler.get("args").is_some() {
        cmd.ends_with(GUARD_TAIL)
    } else {
        first_word(cmd).0.ends_with(GUARD_TAIL)
    }
}

pub fn is_nakama_group(group: &Value) -> bool {
    group["hooks"]
        .as_array()
        .is_some_and(|hs| !hs.is_empty() && hs.iter().all(is_nakama_handler))
}

fn has_nakama_handler(group: &Value) -> bool {
    group["hooks"]
        .as_array()
        .is_some_and(|hs| hs.iter().any(is_nakama_handler))
}

fn is_wrapped(cmd: &str) -> bool {
    first_word(cmd).0.ends_with(FORWARDER_TAIL)
}

pub fn connect_hooks(
    doc: &mut Document,
    marker: &mut EditMarker,
    exec_form: bool,
) -> Result<(), EditError> {
    let hooks = doc.ensure(&JsonPath::root(), "hooks", Container::Object, marker)?;
    for event in EVENTS {
        let array = doc.ensure(&hooks, event, Container::Array, marker)?;
        let Some(Value::Array(groups)) = doc.value(&array)? else {
            unreachable!("ensure made an array");
        };
        let want = serde_json::to_value(group(event, exec_form)).unwrap();
        let mixed = groups
            .iter()
            .any(|g| has_nakama_handler(g) && !is_nakama_group(g));
        match groups.iter().position(is_nakama_group) {
            // A Nakama handler in the user's own group already reports this event.
            None if mixed => {}
            Some(i) if groups[i] == want => {}
            Some(i) => doc.replace(&array.index(i), &group(event, exec_form))?,
            None => {
                doc.append(&array, &group(event, exec_form), marker)?;
            }
        }
    }
    Ok(())
}

pub fn disconnect_hooks(doc: &mut Document, marker: &EditMarker) -> Result<(), EditError> {
    let hooks = JsonPath::keys(["hooks"]);
    if let Some(Value::Object(events)) = doc.value(&hooks)? {
        for event in events.keys() {
            let array = hooks.key(event);
            doc.remove_elements_where(&array, is_nakama_group, marker)?;
            // Tags work per handler: take Nakama's out of a group the user owns.
            if let Some(Value::Array(groups)) = doc.value(&array)? {
                for index in 0..groups.len() {
                    let handlers = array.index(index).key("hooks");
                    doc.remove_elements_where(&handlers, is_nakama_handler, marker)?;
                }
            }
        }
    }
    doc.prune_created(marker)
}

/// The status line command wrapped by Nakama's forwarder.
pub fn wrapped_statusline(cmd: &str) -> String {
    format!(
        "{} {}",
        sh_quote(&format!("{HOME}{FORWARDER_TAIL}")),
        sh_quote(cmd)
    )
}

pub fn connect_statusline(doc: &mut Document, marker: &mut EditMarker) -> Result<(), EditError> {
    let forwarder = sh_quote(&format!("{HOME}{FORWARDER_TAIL}"));
    let line = JsonPath::keys(["statusLine"]);
    match doc.value(&line)? {
        None => {
            let entry = StatusLine {
                kind: "command",
                command: forwarder,
            };
            doc.insert_member(&JsonPath::root(), "statusLine", &entry, marker)?;
        }
        Some(value) => {
            if let Some(cmd) = value["command"].as_str()
                && !is_wrapped(cmd)
            {
                let wrapped = wrapped_statusline(cmd);
                doc.replace_keeping_original(&line.key("command"), &wrapped, marker)?;
            }
        }
    }
    Ok(())
}

pub fn disconnect_statusline(doc: &mut Document, marker: &EditMarker) -> Result<(), EditError> {
    let line = JsonPath::keys(["statusLine"]);
    let command = line.key("command");
    let Some(Value::String(cmd)) = doc.value(&command)? else {
        return Ok(());
    };
    if !is_wrapped(&cmd) || doc.restore_original(&command, marker)? {
        return Ok(());
    }
    let (_, rest) = first_word(&cmd);
    if rest.is_empty() {
        doc.remove(&line, marker)?;
    } else {
        let (original, after) = first_word(rest);
        assert!(after.is_empty());
        doc.replace(&command, &original)?;
    }
    Ok(())
}

/// Connect for `settings.json`: the hooks and the wrapped status line.
pub fn connect_settings(
    doc: &mut Document,
    marker: &mut EditMarker,
    exec_form: bool,
) -> Result<(), EditError> {
    connect_hooks(doc, marker, exec_form)?;
    connect_statusline(doc, marker)
}

pub fn disconnect_settings(doc: &mut Document, marker: &EditMarker) -> Result<(), EditError> {
    disconnect_statusline(doc, marker)?;
    disconnect_hooks(doc, marker)
}

#[derive(Debug, PartialEq, Eq)]
pub enum McpError {
    Edit(EditError),
    NameTaken,
}

impl From<EditError> for McpError {
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

/// Connect for `~/.claude.json`: the `nakama` MCP server; refused when the name is taken (Q39).
pub fn connect_mcp(doc: &mut Document, marker: &mut EditMarker) -> Result<(), McpError> {
    let entry_path = JsonPath::keys(["mcpServers", "nakama"]);
    let want = serde_json::to_value(mcp_entry()).unwrap();
    match doc.value(&entry_path)? {
        Some(v) if v == want => return Ok(()),
        Some(v) if is_nakama_handler(&v) => doc.replace(&entry_path, &mcp_entry())?,
        Some(_) => return Err(McpError::NameTaken),
        None => {
            let servers = doc.ensure(&JsonPath::root(), "mcpServers", Container::Object, marker)?;
            doc.insert_member(&servers, "nakama", &mcp_entry(), marker)?;
        }
    }
    Ok(())
}

pub fn disconnect_mcp(doc: &mut Document, marker: &EditMarker) -> Result<(), EditError> {
    let entry_path = JsonPath::keys(["mcpServers", "nakama"]);
    if doc
        .value(&entry_path)?
        .is_some_and(|v| is_nakama_handler(&v))
    {
        doc.remove(&entry_path, marker)?;
    }
    doc.prune_created(marker)
}

/// The Q38 oracle: removes Nakama's hooks and MCP entry from a parsed value, then the keys the
/// marker records as created that are empty, as a structural (not textual) edit would.
pub fn strip_nakama(value: &mut Value, marker: &EditMarker) {
    if let Some(Value::Object(events)) = value.get_mut("hooks") {
        for groups in events.values_mut() {
            if let Value::Array(groups) = groups {
                groups.retain(|g| !is_nakama_group(g));
                for group in groups {
                    if let Some(Value::Array(handlers)) = group.get_mut("hooks") {
                        handlers.retain(|h| !is_nakama_handler(h));
                    }
                }
            }
        }
    }
    if let Some(Value::Object(servers)) = value.get_mut("mcpServers")
        && servers.get("nakama").is_some_and(is_nakama_handler)
    {
        servers.remove("nakama");
    }
    let mut created = marker.created.clone();
    created.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for path in created {
        let (parent, Segment::Key(key)) = path.split_last().unwrap() else {
            continue;
        };
        let mut node = &mut *value;
        for segment in parent.segments() {
            node = match segment {
                Segment::Key(k) => &mut node[k.as_str()],
                Segment::Index(i) => &mut node[*i],
            };
        }
        let empty = match node.get(key.as_str()) {
            Some(Value::Object(o)) => o.is_empty(),
            Some(Value::Array(a)) => a.is_empty(),
            _ => false,
        };
        if empty && let Value::Object(members) = node {
            members.remove(key.as_str());
        }
    }
}
