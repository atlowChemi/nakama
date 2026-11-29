//! Nakama's entries, the tagging rules that find them again, and the add and remove logic, written
//! once over the [`Doc`] trait so every editing approach runs the same plan.

use serde_json::{Value, json};

pub type Path = Vec<String>;

/// The primitive edits an editing approach must offer.
pub trait Doc {
    fn value(&self, path: &[String]) -> Option<Value>;
    /// The raw JSON text of a value, exactly as written.
    fn raw(&self, path: &[String]) -> Option<String>;
    fn insert_member(&mut self, obj: &[String], key: &str, value: &Value, rec: &mut Record);
    fn append(&mut self, arr: &[String], value: &Value, rec: &mut Record);
    fn set_raw(&mut self, path: &[String], raw: &str);
    /// Removes child `index` of the container at `path`.
    fn remove(&mut self, path: &[String], index: usize, rec: &Record);
    fn text(&self) -> String;
}

/// What the install marker would hold: which keys Nakama created, the original text inside any
/// empty container Nakama filled, and the status line command's raw original literal.
#[derive(Debug, Default, Clone)]
pub struct Record {
    pub created: Vec<Path>,
    pub interiors: Vec<(Path, String)>,
    pub statusline_raw: Option<String>,
    /// When false, `remove` ignores everything above (to show what the marker buys).
    pub disabled: bool,
}

impl Record {
    pub fn interior(&self, path: &[String]) -> Option<&str> {
        if self.disabled {
            return None;
        }
        self.interiors
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, s)| s.as_str())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "created": self.created,
            "interiors": self.interiors.iter().map(|(p, s)| json!({"path": p, "text": s})).collect::<Vec<_>>(),
            "statuslineRaw": self.statusline_raw,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let paths = |v: &Value| -> Path {
            v.as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect()
        };
        Record {
            created: v["created"].as_array().unwrap().iter().map(paths).collect(),
            interiors: v["interiors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| (paths(&i["path"]), i["text"].as_str().unwrap().to_owned()))
                .collect(),
            statusline_raw: v["statuslineRaw"].as_str().map(str::to_owned),
            disabled: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The home directory whose `.nakama/bin` holds the guard and forwarder.
    pub home: String,
    /// Hook entries in exec form (`command` + `args`, no shell) instead of a shell command line.
    pub exec_form: bool,
    /// Register every hook without `async` (for comparing process parentage).
    pub sync: bool,
    pub events: Vec<String>,
}

pub const ALL_EVENTS: &[&str] = &[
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

/// Tags: a path ending in one of these is Nakama's.
const GUARD_TAIL: &str = "/.nakama/bin/nakama-hook";
const FORWARDER_TAIL: &str = "/.nakama/bin/nakama-statusline";

impl Config {
    fn guard(&self) -> String {
        format!("{}{GUARD_TAIL}", self.home)
    }

    fn forwarder(&self) -> String {
        format!("{}{FORWARDER_TAIL}", self.home)
    }

    pub fn hook_group(&self, event: &str) -> Value {
        let mut handler = if self.exec_form {
            json!({"type": "command", "command": self.guard(), "args": [event]})
        } else {
            json!({"type": "command", "command": format!("{} {event}", sh_quote(&self.guard()))})
        };
        // Hooks that never return a decision run in the background (PRD 05 FR-11a).
        if event != "PermissionRequest" && !self.sync {
            handler["async"] = json!(true);
        }
        json!({"hooks": [handler]})
    }

    pub fn mcp_entry(&self) -> Value {
        // Q10's proposal: the guard with an `mcp` argument. Same key order `claude mcp add` writes.
        json!({"type": "stdio", "command": self.guard(), "args": ["mcp"], "env": {}})
    }

    fn wrap_statusline(&self, original: Option<&str>) -> String {
        match original {
            Some(cmd) => format!("{} {}", sh_quote(&self.forwarder()), sh_quote(cmd)),
            None => sh_quote(&self.forwarder()),
        }
    }
}

pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Splits a shell command line into its first word (unquoted) and the rest.
fn first_word(cmd: &str) -> (String, &str) {
    let mut word = String::new();
    let mut chars = cmd.char_indices().peekable();
    let mut in_single = false;
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' => in_single = !in_single,
            '\\' if !in_single => {
                if let Some((_, n)) = chars.next() {
                    word.push(n);
                }
            }
            ' ' | '\t' if !in_single => return (word, cmd[i..].trim_start()),
            _ => word.push(c),
        }
    }
    (word, "")
}

/// Undoes [`sh_quote`]: the whole of `s` must be one single-quoted word.
fn sh_unquote(s: &str) -> Option<String> {
    let (word, rest) = first_word(s);
    rest.is_empty().then_some(word)
}

pub fn is_nakama_handler(h: &Value) -> bool {
    let Some(cmd) = h["command"].as_str() else {
        return false;
    };
    if h.get("args").is_some() {
        return cmd.ends_with(GUARD_TAIL);
    }
    first_word(cmd).0.ends_with(GUARD_TAIL)
}

pub fn is_nakama_group(g: &Value) -> bool {
    g["hooks"]
        .as_array()
        .is_some_and(|hs| !hs.is_empty() && hs.iter().all(is_nakama_handler))
}

fn is_wrapped_statusline(cmd: &str) -> bool {
    first_word(cmd).0.ends_with(FORWARDER_TAIL)
}

fn p(keys: &[&str]) -> Path {
    keys.iter().map(|&k| k.to_owned()).collect()
}

fn ensure(
    doc: &mut dyn Doc,
    parent: &[String],
    key: &str,
    empty: Value,
    rec: &mut Record,
) -> Result<(), String> {
    let mut path = parent.to_vec();
    path.push(key.to_owned());
    match doc.value(&path) {
        None => {
            doc.insert_member(parent, key, &empty, rec);
            rec.created.push(path);
            Ok(())
        }
        Some(v) if std::mem::discriminant(&v) == std::mem::discriminant(&empty) => Ok(()),
        Some(_) => Err(format!("{} exists with another type", path.join("."))),
    }
}

pub fn add_settings(doc: &mut dyn Doc, cfg: &Config, rec: &mut Record) -> Result<(), String> {
    ensure(doc, &[], "hooks", json!({}), rec)?;
    for event in &cfg.events {
        ensure(doc, &p(&["hooks"]), event, json!([]), rec)?;
        let arr_path = p(&["hooks", event]);
        let groups = doc.value(&arr_path).unwrap();
        let group = cfg.hook_group(event);
        let has_handler = |g: &Value| {
            g["hooks"]
                .as_array()
                .is_some_and(|hs| hs.iter().any(is_nakama_handler))
        };
        let mixed = groups
            .as_array()
            .unwrap()
            .iter()
            .any(|g| has_handler(g) && !is_nakama_group(g));
        match groups.as_array().unwrap().iter().position(is_nakama_group) {
            // A Nakama handler inside the user's own group already reports this event.
            None if mixed => {}
            Some(i) if groups[i] == group => {}
            Some(i) => {
                doc.remove(&arr_path, i, rec);
                doc.append(&arr_path, &group, rec);
            }
            None => doc.append(&arr_path, &group, rec),
        }
    }
    match doc.value(&p(&["statusLine"])) {
        None => {
            let line = json!({"type": "command", "command": cfg.wrap_statusline(None)});
            doc.insert_member(&[], "statusLine", &line, rec);
            rec.created.push(p(&["statusLine"]));
        }
        Some(line) => {
            if let Some(cmd) = line["command"].as_str()
                && !is_wrapped_statusline(cmd)
            {
                let cmd_path = p(&["statusLine", "command"]);
                rec.statusline_raw = doc.raw(&cmd_path);
                let wrapped = Value::String(cfg.wrap_statusline(Some(cmd)));
                doc.set_raw(&cmd_path, &serde_json::to_string(&wrapped).unwrap());
            }
        }
    }
    Ok(())
}

pub fn remove_settings(doc: &mut dyn Doc, rec: &Record) -> Result<(), String> {
    if let Some(Value::Object(hooks)) = doc.value(&p(&["hooks"])) {
        for (event, groups) in hooks {
            let Some(groups) = groups.as_array() else {
                continue;
            };
            for i in (0..groups.len()).rev() {
                if is_nakama_group(&groups[i]) {
                    doc.remove(&p(&["hooks", &event]), i, rec);
                } else if let Some(handlers) = groups[i]["hooks"].as_array() {
                    // Tags work per handler: take Nakama's out of a group the user owns.
                    let path = p(&["hooks", &event, &i.to_string(), "hooks"]);
                    for j in (0..handlers.len()).rev() {
                        if is_nakama_handler(&handlers[j]) {
                            doc.remove(&path, j, rec);
                        }
                    }
                }
            }
        }
    }
    if let Some(cmd) = doc
        .value(&p(&["statusLine", "command"]))
        .and_then(|v| v.as_str().map(str::to_owned))
        && is_wrapped_statusline(&cmd)
    {
        let created = !rec.disabled && rec.created.contains(&p(&["statusLine"]));
        let (_, rest) = first_word(&cmd);
        if rest.is_empty() && created {
            let idx = member_index(doc, &[], "statusLine");
            doc.remove(&[], idx, rec);
        } else if let Some(raw) = rec.statusline_raw.as_ref().filter(|_| !rec.disabled) {
            doc.set_raw(&p(&["statusLine", "command"]), raw);
        } else if let Some(original) = sh_unquote(rest) {
            doc.set_raw(
                &p(&["statusLine", "command"]),
                &serde_json::to_string(&original).unwrap(),
            );
        }
    }
    cleanup_created(doc, rec);
    Ok(())
}

pub fn add_global(doc: &mut dyn Doc, cfg: &Config, rec: &mut Record) -> Result<(), String> {
    ensure(doc, &[], "mcpServers", json!({}), rec)?;
    let entry = cfg.mcp_entry();
    match doc.value(&p(&["mcpServers", "nakama"])) {
        Some(v) if v == entry => Ok(()),
        Some(v) if is_nakama_handler(&v) => {
            doc.set_raw(
                &p(&["mcpServers", "nakama"]),
                &serde_json::to_string(&entry).unwrap(),
            );
            Ok(())
        }
        Some(_) => Err("an MCP server named nakama exists and is not Nakama's".into()),
        None => {
            doc.insert_member(&p(&["mcpServers"]), "nakama", &entry, rec);
            Ok(())
        }
    }
}

pub fn remove_global(doc: &mut dyn Doc, rec: &Record) -> Result<(), String> {
    if let Some(v) = doc.value(&p(&["mcpServers", "nakama"]))
        && is_nakama_handler(&v)
    {
        let idx = member_index(doc, &p(&["mcpServers"]), "nakama");
        doc.remove(&p(&["mcpServers"]), idx, rec);
    }
    cleanup_created(doc, rec);
    Ok(())
}

fn member_index(doc: &dyn Doc, obj: &[String], key: &str) -> usize {
    doc.value(obj)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .position(|k| k == key)
        .unwrap()
}

/// Removes keys Nakama created, deepest first, if they are empty again.
fn cleanup_created(doc: &mut dyn Doc, rec: &Record) {
    if rec.disabled {
        return;
    }
    let mut created = rec.created.clone();
    created.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for path in created {
        let empty = match doc.value(&path) {
            Some(Value::Object(o)) => o.is_empty(),
            Some(Value::Array(a)) => a.is_empty(),
            _ => false,
        };
        if empty {
            let (key, parent) = path.split_last().unwrap();
            let idx = member_index(doc, parent, key);
            doc.remove(parent, idx, rec);
        }
    }
}
