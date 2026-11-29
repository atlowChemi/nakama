//! The three candidate editing approaches, each implementing [`Doc`].

use crate::nakama::{Doc, Record};
use crate::spans;
use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstContainerNode, CstInputValue, CstNode, CstRootNode};
use serde_json::Value;

// ---------------------------------------------------------------------------------------------
// A. Span-guided text splice.
// ---------------------------------------------------------------------------------------------

pub struct Splice {
    buf: String,
    unit: String,
    nl: &'static str,
}

impl Splice {
    pub fn new(text: &str) -> Self {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        // The indent unit is the indentation of the first indented line.
        let unit = text
            .lines()
            .skip(1)
            .find_map(|l| {
                let trimmed = l.trim_start_matches([' ', '\t']);
                (!trimmed.is_empty() && trimmed.len() != l.len())
                    .then(|| l[..l.len() - trimmed.len()].to_owned())
            })
            .unwrap_or_else(|| "  ".to_owned());
        Splice {
            buf: text.to_owned(),
            unit,
            nl,
        }
    }

    fn tree(&self) -> spans::Node {
        spans::parse(&self.buf).expect("splice produced invalid JSON")
    }

    /// The indentation of the line `pos` is on.
    fn line_indent(&self, pos: usize) -> String {
        let line_start = self.buf[..pos].rfind('\n').map_or(0, |i| i + 1);
        self.buf[line_start..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    }

    /// Renders a value pretty-printed with this file's unit, every line after the first indented by `base`.
    fn render(&self, value: &Value, base: &str) -> String {
        let mut out = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(self.unit.as_bytes());
        let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
        serde::Serialize::serialize(value, &mut ser).unwrap();
        let s = String::from_utf8(out).unwrap();
        s.replace('\n', &format!("{}{base}", self.nl))
    }

    fn insert_child(
        &mut self,
        path: &[String],
        child: impl Fn(&Self, &str) -> String,
        rec: &mut Record,
    ) {
        let tree = self.tree();
        let node = tree.at(path).unwrap().clone();
        let indent = self.line_indent(node.start);
        let child_indent = format!("{indent}{}", self.unit);
        let text = child(self, &child_indent);
        let spans = node.child_spans();
        let interior = &self.buf[node.start + 1..node.end - 1];
        if let Some(&(_, last_end)) = spans.last() {
            let multiline = self.buf[node.start..node.end].contains('\n');
            let insert = if multiline {
                format!(",{}{child_indent}{text}", self.nl)
            } else {
                format!(", {text}")
            };
            self.buf.insert_str(last_end, &insert);
        } else if interior.contains('\n') {
            // An empty container already spread over lines: keep its closing line as it is.
            let insert = format!("{}{child_indent}{text}", self.nl);
            self.buf.insert_str(node.start + 1, &insert);
        } else {
            rec.interiors.push((path.to_vec(), interior.to_owned()));
            let replacement = format!("{}{child_indent}{text}{}{indent}", self.nl, self.nl);
            self.buf
                .replace_range(node.start + 1..node.end - 1, &replacement);
        }
    }
}

impl Doc for Splice {
    fn value(&self, path: &[String]) -> Option<Value> {
        let tree = self.tree();
        let node = tree.at(path)?;
        serde_json::from_str(&self.buf[node.start..node.end]).ok()
    }

    fn raw(&self, path: &[String]) -> Option<String> {
        let tree = self.tree();
        let node = tree.at(path)?;
        Some(self.buf[node.start..node.end].to_owned())
    }

    fn insert_member(&mut self, obj: &[String], key: &str, value: &Value, rec: &mut Record) {
        let key = serde_json::to_string(key).unwrap();
        self.insert_child(
            obj,
            |s, ind| format!("{key}: {}", s.render(value, ind)),
            rec,
        );
    }

    fn append(&mut self, arr: &[String], value: &Value, rec: &mut Record) {
        self.insert_child(arr, |s, ind| s.render(value, ind), rec);
    }

    fn set_raw(&mut self, path: &[String], raw: &str) {
        let tree = self.tree();
        let node = tree.at(path).unwrap();
        self.buf.replace_range(node.start..node.end, raw);
    }

    fn remove(&mut self, path: &[String], index: usize, rec: &Record) {
        let tree = self.tree();
        let node = tree.at(path).unwrap().clone();
        let spans = node.child_spans();
        let (start, end) = spans[index];
        if index > 0 {
            // Delete from the end of the previous child: its comma, the whitespace, and this child.
            self.buf.replace_range(spans[index - 1].1..end, "");
        } else if let Some(&(next_start, _)) = spans.get(1) {
            self.buf.replace_range(start..next_start, "");
        } else if let Some(interior) = rec.interior(path) {
            self.buf
                .replace_range(node.start + 1..node.end - 1, interior);
        } else {
            self.buf.replace_range(node.start + 1..end, "");
        }
    }

    fn text(&self) -> String {
        self.buf.clone()
    }
}

// ---------------------------------------------------------------------------------------------
// B. CST editor (jsonc-parser, the crate dprint and Deno use to edit config files).
// ---------------------------------------------------------------------------------------------

pub struct Cst {
    root: CstRootNode,
}

impl Cst {
    pub fn new(text: &str) -> Self {
        Cst {
            root: CstRootNode::parse(text, &ParseOptions::default()).unwrap(),
        }
    }

    fn node(&self, path: &[String]) -> Option<CstNode> {
        let mut node = self.root.value()?;
        for key in path {
            node = match node.as_array() {
                Some(a) => a.elements().get(key.parse::<usize>().ok()?)?.clone(),
                None => node.as_object()?.get(key)?.value()?,
            };
        }
        Some(node)
    }

    fn container(&self, path: &[String]) -> CstContainerNode {
        match self.node(path).unwrap() {
            CstNode::Container(c) => c,
            CstNode::Leaf(_) => panic!("not a container"),
        }
    }
}

pub fn to_input(v: &Value) -> CstInputValue {
    match v {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(to_input).collect()),
        Value::Object(o) => {
            CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), to_input(v))).collect())
        }
    }
}

impl Doc for Cst {
    fn value(&self, path: &[String]) -> Option<Value> {
        serde_json::from_str(&self.node(path)?.to_string()).ok()
    }

    fn raw(&self, path: &[String]) -> Option<String> {
        Some(self.node(path)?.to_string())
    }

    fn insert_member(&mut self, obj: &[String], key: &str, value: &Value, _rec: &mut Record) {
        self.node(obj)
            .unwrap()
            .as_object()
            .unwrap()
            .append(key, to_input(value));
    }

    fn append(&mut self, arr: &[String], value: &Value, _rec: &mut Record) {
        self.node(arr)
            .unwrap()
            .as_array()
            .unwrap()
            .append(to_input(value));
    }

    fn set_raw(&mut self, path: &[String], raw: &str) {
        let node = self.node(path).unwrap();
        if let Some(s) = node.as_string_lit() {
            s.set_raw_value(raw.to_owned());
        } else {
            let v: Value = serde_json::from_str(raw).unwrap();
            match node {
                CstNode::Container(c) => {
                    c.as_object().map(|o| o.replace_with(to_input(&v)));
                }
                CstNode::Leaf(_) => panic!("unsupported"),
            }
        }
    }

    fn remove(&mut self, path: &[String], index: usize, _rec: &Record) {
        let c = self.container(path);
        if let Some(o) = c.as_object() {
            o.properties()[index].clone().remove();
        } else if let Some(a) = c.as_array() {
            a.elements()[index].clone().remove();
        }
    }

    fn text(&self) -> String {
        self.root.to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// C. Parse and reserialize (serde_json, key order kept, indent and final newline detected).
// ---------------------------------------------------------------------------------------------

pub struct Reserialize {
    value: Value,
    indent: String,
    trailing_newline: bool,
}

impl Reserialize {
    pub fn new(text: &str) -> Self {
        let indent = Splice::new(text).unit;
        Reserialize {
            value: serde_json::from_str(text).unwrap(),
            indent,
            trailing_newline: text.ends_with('\n'),
        }
    }

    fn at(&mut self, path: &[String]) -> &mut Value {
        let mut v = &mut self.value;
        for k in path {
            v = if v.is_array() {
                v.get_mut(k.parse::<usize>().unwrap())
            } else {
                v.get_mut(k)
            }
            .unwrap();
        }
        v
    }
}

pub fn pretty(value: &Value, indent: &str) -> String {
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    serde::Serialize::serialize(value, &mut ser).unwrap();
    String::from_utf8(out).unwrap()
}

impl Doc for Reserialize {
    fn value(&self, path: &[String]) -> Option<Value> {
        let mut v = &self.value;
        for k in path {
            v = if v.is_array() {
                v.get(k.parse::<usize>().ok()?)
            } else {
                v.get(k)
            }?;
        }
        Some(v.clone())
    }

    fn raw(&self, path: &[String]) -> Option<String> {
        self.value(path).map(|v| serde_json::to_string(&v).unwrap())
    }

    fn insert_member(&mut self, obj: &[String], key: &str, value: &Value, _rec: &mut Record) {
        self.at(obj)
            .as_object_mut()
            .unwrap()
            .insert(key.to_owned(), value.clone());
    }

    fn append(&mut self, arr: &[String], value: &Value, _rec: &mut Record) {
        self.at(arr).as_array_mut().unwrap().push(value.clone());
    }

    fn set_raw(&mut self, path: &[String], raw: &str) {
        *self.at(path) = serde_json::from_str(raw).unwrap();
    }

    fn remove(&mut self, path: &[String], index: usize, _rec: &Record) {
        match self.at(path) {
            Value::Object(o) => {
                let key = o.keys().nth(index).unwrap().clone();
                o.shift_remove(&key);
            }
            Value::Array(a) => {
                a.remove(index);
            }
            _ => {}
        }
    }

    fn text(&self) -> String {
        let mut s = pretty(&self.value, &self.indent);
        if self.trailing_newline {
            s.push('\n');
        }
        s
    }
}

/// What Claude Code writes for `~/.claude.json`: `JSON.stringify(config, null, 2)`, no final newline.
pub fn stringify(text: &str) -> String {
    pretty(&serde_json::from_str(text).unwrap(), "  ")
}
