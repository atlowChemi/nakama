//! One-line tool summaries for `tool.started` (PRD 04 FR-7).
//!
//! Each known tool is summarized by the one input field that says what the call does: the first
//! line of a Bash command, the file an edit touches, the pattern a search looks for. The summary
//! travels in full (spec question Q30); it is one line because [`ToolInput`] keeps only first
//! lines. Other tools, MCP tools included, get no summary rather than a guess at which input field
//! is safe and meaningful to show.

use super::payload::ToolInput;

/// The summary of a call to `tool_name` with `input`, if the tool has one.
pub fn summary(tool_name: &str, input: Option<ToolInput>) -> Option<String> {
    let input = input?;
    match tool_name {
        "Bash" => input.command.and_then(|command| command.first_line),
        "Read" | "Edit" | "MultiEdit" | "Write" => input.file_path,
        "NotebookEdit" => input.notebook_path,
        "LS" => input.path,
        "Glob" | "Grep" => input.pattern,
        "WebFetch" => input.url,
        "WebSearch" => input.query,
        "Task" | "Agent" => input.description,
        "Skill" => input.skill,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summarize(tool_name: &str, input: &str) -> Option<String> {
        summary(tool_name, Some(serde_json::from_str(input).unwrap()))
    }

    #[test]
    fn each_known_tool_has_its_summary() {
        let cases = [
            (
                "Bash",
                r#"{"command": "cargo test", "description": "Run tests"}"#,
                "cargo test",
            ),
            (
                "Read",
                r#"{"file_path": "/work/src/lib.rs", "limit": 20}"#,
                "/work/src/lib.rs",
            ),
            (
                "Edit",
                r#"{"file_path": "/work/a.rs", "old_string": "a", "new_string": "b"}"#,
                "/work/a.rs",
            ),
            (
                "MultiEdit",
                r#"{"file_path": "/work/b.rs", "edits": []}"#,
                "/work/b.rs",
            ),
            (
                "Write",
                r#"{"file_path": "/work/c.rs", "content": "fn main() {}"}"#,
                "/work/c.rs",
            ),
            (
                "NotebookEdit",
                r#"{"notebook_path": "/work/n.ipynb", "new_source": "x"}"#,
                "/work/n.ipynb",
            ),
            ("LS", r#"{"path": "/work"}"#, "/work"),
            (
                "Glob",
                r#"{"pattern": "**/*.rs", "path": "/work"}"#,
                "**/*.rs",
            ),
            (
                "Grep",
                r#"{"pattern": "fn main", "output_mode": "content"}"#,
                "fn main",
            ),
            (
                "WebFetch",
                r#"{"url": "https://example.com/", "prompt": "x"}"#,
                "https://example.com/",
            ),
            (
                "WebSearch",
                r#"{"query": "serde ignoredany"}"#,
                "serde ignoredany",
            ),
            (
                "Task",
                r#"{"description": "Find callers", "prompt": "long", "subagent_type": "Explore"}"#,
                "Find callers",
            ),
            (
                "Agent",
                r#"{"description": "Review diff", "prompt": "long"}"#,
                "Review diff",
            ),
            (
                "Skill",
                r#"{"skill": "code-review", "args": "high"}"#,
                "code-review",
            ),
        ];
        for (tool_name, input, expected) in cases {
            assert_eq!(
                summarize(tool_name, input).as_deref(),
                Some(expected),
                "{tool_name}"
            );
        }
    }

    #[test]
    fn bash_keeps_the_first_line_of_the_command() {
        assert_eq!(
            summarize("Bash", r#"{"command": "\ncd /work &&\n  cargo test\n"}"#).as_deref(),
            Some("cd /work && …")
        );
    }

    #[test]
    fn other_tools_have_no_summary() {
        for tool_name in [
            "TodoWrite",
            "mcp__github__create_issue",
            "AskUserQuestion",
            "",
        ] {
            assert_eq!(
                summarize(
                    tool_name,
                    r#"{"command": "x", "file_path": "/f", "query": "q"}"#
                ),
                None,
                "{tool_name}"
            );
        }
    }

    #[test]
    fn missing_input_or_field_has_no_summary() {
        assert_eq!(summary("Bash", None), None);
        assert_eq!(summarize("Bash", r#"{"description": "Run tests"}"#), None);
        assert_eq!(summarize("Read", r#"{"file_path": 7}"#), None);
    }
}
