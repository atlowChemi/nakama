//! A file's own layout (indent unit, line ending, separators), and rendering new values in it.

use super::parse::{Kind, Node};

/// How a file is written, read from the file itself.
#[derive(Debug, Clone)]
pub(super) struct Style {
    /// One level of indentation: two or four spaces, a tab, …
    pub unit: String,
    /// `"\n"` or `"\r\n"`: the file's first. Edits use the one just before the line they anchor
    /// to, so a file that mixes them keeps each part's own.
    pub newline: &'static str,
    /// Between a key and its value: `": "` in most files, `":"` in compact ones.
    pub colon: String,
    /// Between two children on one line, comma included: `", "` or `","`.
    pub comma: String,
}

/// How to render a value.
#[derive(Debug, Clone, Copy)]
pub(super) enum Layout<'a> {
    /// One child per line, each line after the first indented from `base`.
    Pretty { base: &'a str },
    /// All on one line.
    Inline,
}

impl Style {
    pub fn detect(text: &str, root: &Node) -> Self {
        let newline = match text.find('\n') {
            Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => "\r\n",
            _ => "\n",
        };
        let single_line = !text[root.start..root.end].contains('\n');
        let mut style = Self {
            unit: String::new(),
            newline,
            colon: String::new(),
            comma: String::new(),
        };
        style.scan(text, root);
        if style.unit.is_empty() {
            "  ".clone_into(&mut style.unit);
        }
        if style.colon.is_empty() {
            ": ".clone_into(&mut style.colon);
        }
        if style.comma.is_empty() {
            let compact = single_line && !root.child_spans().is_empty();
            (if compact { "," } else { ", " }).clone_into(&mut style.comma);
        }
        style
    }

    /// Takes the indent unit, colon and comma from the first places in the file that show them.
    fn scan(&mut self, text: &str, node: &Node) {
        let spans = node.child_spans();
        if let Some(&(first, _)) = spans.first()
            && self.unit.is_empty()
            && text[node.start..first].contains('\n')
            && starts_line(text, first)
        {
            let outer = line_indent(text, node.start);
            if let Some(unit) = line_indent(text, first).strip_prefix(outer)
                && !unit.is_empty()
            {
                unit.clone_into(&mut self.unit);
            }
        }
        if self.comma.is_empty()
            && let Some(&[(_, prev_end), (next_start, _)]) = spans.get(..2)
        {
            let between = &text[prev_end..next_start];
            if !between.contains('\n') {
                between.clone_into(&mut self.comma);
            }
        }
        match &node.kind {
            Kind::Object(members) => {
                for member in members {
                    let between = &text[member.key_end..member.value.start];
                    if self.colon.is_empty() && !between.contains('\n') {
                        between.clone_into(&mut self.colon);
                    }
                    self.scan(text, &member.value);
                }
            }
            Kind::Array(elements) => {
                for element in elements {
                    self.scan(text, element);
                }
            }
            Kind::Scalar => {}
        }
    }

    /// Renders `node`, a value parsed from `src`, in this style. Scalars are copied as written.
    pub fn render(&self, src: &str, node: &Node, layout: Layout<'_>) -> String {
        let mut out = String::new();
        self.render_into(src, node, layout, &mut out);
        out
    }

    fn render_into(&self, src: &str, node: &Node, layout: Layout<'_>, out: &mut String) {
        let (open, close) = match &node.kind {
            Kind::Scalar => {
                out.push_str(&src[node.start..node.end]);
                return;
            }
            Kind::Object(_) => ('{', '}'),
            Kind::Array(_) => ('[', ']'),
        };
        out.push(open);
        let children: Vec<(Option<&str>, &Node)> = match &node.kind {
            Kind::Object(members) => members
                .iter()
                .map(|m| (Some(&src[m.key_start..m.key_end]), &m.value))
                .collect(),
            Kind::Array(elements) => elements.iter().map(|e| (None, e)).collect(),
            Kind::Scalar => Vec::new(),
        };
        let inner_base = match layout {
            Layout::Pretty { base } => format!("{base}{}", self.unit),
            Layout::Inline => String::new(),
        };
        let inner = match layout {
            Layout::Pretty { .. } => Layout::Pretty { base: &inner_base },
            Layout::Inline => Layout::Inline,
        };
        for (i, (key, child)) in children.iter().enumerate() {
            match layout {
                Layout::Pretty { .. } => {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(self.newline);
                    out.push_str(&inner_base);
                }
                Layout::Inline if i > 0 => out.push_str(&self.comma),
                Layout::Inline => {}
            }
            if let Some(key) = key {
                out.push_str(key);
                out.push_str(&self.colon);
            }
            self.render_into(src, child, inner, out);
        }
        if let (Layout::Pretty { base }, false) = (layout, children.is_empty()) {
            out.push_str(self.newline);
            out.push_str(base);
        }
        out.push(close);
    }
}

/// Where the line holding byte `pos` starts.
pub(super) fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// The spaces and tabs that start the line holding byte `pos`.
pub(super) fn line_indent(text: &str, pos: usize) -> &str {
    let line = &text[line_start(text, pos)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Whether only spaces and tabs come before byte `pos` on its line.
pub(super) fn starts_line(text: &str, pos: usize) -> bool {
    text[line_start(text, pos)..pos]
        .bytes()
        .all(|b| b == b' ' || b == b'\t')
}
