//! The folders a tool call works in, read from its input (`tool.started`'s `folders`, spec
//! question Q83).
//!
//! An agent can work in a repository without its shell ever being there: Claude Desktop resets
//! the shell to the session's own folder after every command, so a session that started outside
//! any repository reaches one through absolute paths only. Home places such a session by the
//! folders its calls name.
//!
//! Only absolute paths are read, as written: the folder of a file a call reads or edits, the
//! folder a search runs in, and a folder a shell command `cd`s into at the start of one of its
//! commands. Nothing is expanded or run (no `~`, `$VAR`, globs or command substitution), and a
//! command this reader is not sure of names no folder. A path is cleaned lexically only (repeated
//! and trailing `/`, `.`); one with `..` is passed over.

use nakama_schema::limits::{ELLIPSIS, TOOL_FOLDERS};

use super::payload::ToolInput;

/// The folders a call to `tool_name` with `input` works in, in the order its input names them,
/// each once, at most [`TOOL_FOLDERS`].
pub fn folders(tool_name: &str, input: Option<&ToolInput>) -> Vec<String> {
    let Some(input) = input else {
        return Vec::new();
    };
    let named: Vec<String> = match tool_name {
        "Read" | "Edit" | "MultiEdit" | "Write" => input
            .file_path
            .as_deref()
            .and_then(folder_of)
            .into_iter()
            .collect(),
        "NotebookEdit" => input
            .notebook_path
            .as_deref()
            .and_then(folder_of)
            .into_iter()
            .collect(),
        // The folder searched (Grep may name a file: the resolver walks up from it all the same).
        "Glob" | "Grep" => input
            .path
            .as_deref()
            .and_then(absolute)
            .into_iter()
            .collect(),
        "Bash" => input
            .command
            .as_ref()
            .map(|command| command.folders.clone())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut unique: Vec<String> = Vec::new();
    for folder in named {
        if unique.len() == TOOL_FOLDERS {
            break;
        }
        if !unique.contains(&folder) {
            unique.push(folder);
        }
    }
    unique
}

/// The folder holding the file at `path`, when `path` is absolute and that folder is not `/`.
fn folder_of(path: &str) -> Option<String> {
    let file = absolute(path)?;
    let (folder, _) = file.rsplit_once('/')?;
    (!folder.is_empty()).then(|| folder.to_owned())
}

/// `path` cleaned, when it is absolute and names something below `/`: repeated and trailing
/// slashes and `.` components dropped. `None` for a relative path, one with a `..` component,
/// `/` itself, and a value [`super::lenient::first_line`] cut (it ends in ` …`: the path had more
/// lines).
fn absolute(path: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?;
    if path.ends_with(&format!(" {ELLIPSIS}")) || path.contains('\0') {
        return None;
    }
    let mut clean = String::with_capacity(path.len());
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => {
                clean.push('/');
                clean.push_str(part);
            }
        }
    }
    (!clean.is_empty()).then_some(clean)
}

/// What the helper keeps of a `Bash` command: its first line ([`super::summary`]) and the folders
/// it `cd`s into ([`cd_targets`]). The rest of the command is never kept.
#[derive(Debug, Default)]
pub struct Command {
    pub first_line: Option<String>,
    pub folders: Vec<String>,
}

/// The absolute folders `command` moves to with `cd <folder>` at the start of the command line or
/// right after `&&`, `;` or a newline, in order, each once, at most [`TOOL_FOLDERS`].
///
/// Quotes and comments are followed so a `;` inside them starts nothing. The scan stops at a
/// here-document (`<<`), whose lines are not commands. The folder must be one plain word, or one
/// quoted word, with nothing else after it but the end of that command: a folder with `$`, a
/// backquote, a backslash, a glob or brace character, a `~`, or a relative one, names none.
pub fn cd_targets(command: &str) -> Vec<String> {
    let bytes = command.as_bytes();
    let mut targets: Vec<String> = Vec::new();
    let mut at = 0;
    let mut command_starts = true;
    while at < bytes.len() && targets.len() < TOOL_FOLDERS {
        if command_starts {
            command_starts = false;
            while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\r') {
                at += 1;
            }
            if let Some((folder, end)) = cd_at(command, at) {
                if !targets.contains(&folder) {
                    targets.push(folder);
                }
                at = end;
            }
            continue;
        }
        match bytes[at] {
            b'\'' => match command[at + 1..].find('\'') {
                Some(close) => at += close + 1,
                None => break,
            },
            b'"' => match closing_double_quote(&bytes[at + 1..]) {
                Some(close) => at += close + 1,
                None => break,
            },
            b'\\' => at += 1,
            // A comment starts a word: after a blank, a line break or an operator.
            b'#' if at == 0
                || matches!(
                    bytes[at - 1],
                    b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b')'
                ) =>
            {
                match command[at..].find('\n') {
                    // The newline starts the next command.
                    Some(newline) => at += newline - 1,
                    None => break,
                }
            }
            b'<' if bytes.get(at + 1) == Some(&b'<') => break,
            b';' | b'\n' => command_starts = true,
            b'&' if bytes.get(at + 1) == Some(&b'&') => {
                at += 1;
                command_starts = true;
            }
            _ => {}
        }
        at += 1;
    }
    targets
}

/// Where the double-quoted text that starts `rest` ends: the index of its closing quote.
fn closing_double_quote(rest: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < rest.len() {
        match rest[at] {
            b'\\' => at += 1,
            b'"' => return Some(at),
            _ => {}
        }
        at += 1;
    }
    None
}

/// The folder of a `cd <folder>` command at byte `at` of `command`, and where that command's
/// folder ends. `None` when the command at `at` is not such a `cd`.
fn cd_at(command: &str, at: usize) -> Option<(String, usize)> {
    let rest = command.get(at..)?.strip_prefix("cd")?;
    let after_cd = rest.trim_start_matches([' ', '\t']);
    if after_cd.len() == rest.len() {
        // `cd` with no space after it, or a longer word (`cdk`).
        return None;
    }
    let start = command.len() - after_cd.len();
    let (word, end) = match after_cd.as_bytes().first()? {
        b'\'' => {
            let close = after_cd[1..].find('\'')?;
            (&after_cd[1..=close], start + close + 2)
        }
        b'"' => {
            let close = after_cd[1..].find('"')?;
            let word = &after_cd[1..=close];
            if word.contains(['$', '`', '\\', '!']) {
                return None;
            }
            (word, start + close + 2)
        }
        _ => {
            let length = after_cd
                .find([' ', '\t', '\r', '\n', ';', '&', '|', ')', '<', '>', '('])
                .unwrap_or(after_cd.len());
            let word = &after_cd[..length];
            if word.contains([
                '$', '`', '\\', '\'', '"', '*', '?', '[', ']', '{', '}', '~', '!', '#',
            ]) {
                return None;
            }
            (word, start + length)
        }
    };
    // Nothing but the end of this command may follow: `cd /a b` or `cd /a 2>x` names no folder.
    let tail = command[end..].trim_start_matches([' ', '\t', '\r']);
    let ends = tail.is_empty() || tail.starts_with([';', '\n', '&', '|', ')', '#']);
    if !ends || tail.starts_with("&>") || (tail.starts_with('&') && !tail.starts_with("&&")) {
        return None;
    }
    Some((absolute(word)?, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(tool_name: &str, input: &str) -> Vec<String> {
        folders(tool_name, Some(&serde_json::from_str(input).unwrap()))
    }

    #[test]
    fn file_tools_name_the_folder_of_their_file() {
        for tool_name in ["Read", "Edit", "MultiEdit", "Write"] {
            assert_eq!(
                named(
                    tool_name,
                    r#"{"file_path": "/repo/src/x.rs", "content": "secret"}"#
                ),
                ["/repo/src"],
                "{tool_name}"
            );
        }
        assert_eq!(
            named("NotebookEdit", r#"{"notebook_path": "/repo/n/a.ipynb"}"#),
            ["/repo/n"]
        );
    }

    #[test]
    fn searches_name_the_folder_they_search() {
        assert_eq!(
            named(
                "Glob",
                r#"{"pattern": "/elsewhere/**/*.rs", "path": "/repo/src/"}"#
            ),
            ["/repo/src"]
        );
        assert_eq!(
            named("Grep", r#"{"pattern": "fn main", "path": "/repo"}"#),
            ["/repo"]
        );
        // A search with no folder, or only a pattern, names none.
        assert!(named("Glob", r#"{"pattern": "/repo/**/*.rs"}"#).is_empty());
    }

    #[test]
    fn a_bash_command_names_the_folders_it_cds_into() {
        assert_eq!(
            named("Bash", r#"{"command": "cd /repo && git status"}"#),
            ["/repo"]
        );
        assert_eq!(
            named(
                "Bash",
                r#"{"command": "cd /a; make\n  cd '/b c' && ls\ncd \"/d\"\ncd /a"}"#
            ),
            ["/a", "/b c", "/d"]
        );
    }

    #[test]
    fn relative_and_expanded_paths_name_no_folder() {
        for path in [
            "src/x.rs",
            "./x.rs",
            "~/repo/x.rs",
            "$HOME/repo/x.rs",
            "/x.rs",
            "/repo/../etc/x",
            "",
        ] {
            let input = serde_json::json!({ "file_path": path }).to_string();
            assert!(named("Read", &input).is_empty(), "{path:?}");
        }
        for command in [
            "cd repo && ls",
            "cd ~/repo",
            "cd ~",
            "cd $HOME/repo",
            "cd \"$HOME/repo\"",
            "cd ${REPO}",
            "cd `pwd`/x",
            "cd $(git rev-parse --show-toplevel)",
            "cd /repo/*",
            "cd /repo/{a,b}",
            "cd /re\\ po",
            "cd -",
            "cd",
            "cd /repo extra",
            "cd /repo 2>/dev/null",
            "cd /repo & ls",
            "cdk /repo",
            "echo cd /repo",
            "ls || cd /repo",
            "ls | cd /repo",
            "(cd /repo)",
        ] {
            let input = serde_json::json!({ "command": command }).to_string();
            assert!(named("Bash", &input).is_empty(), "{command:?}");
        }
    }

    #[test]
    fn separators_inside_quotes_comments_and_here_documents_start_nothing() {
        for command in [
            "echo 'a; cd /repo'",
            "echo \"a && cd /repo\"",
            "echo a \\; cd /repo",
            "ls # then; cd /repo",
            "cat <<EOF\ncd /repo\nEOF",
            "echo 'unclosed; cd /repo",
            "ls\n# old; cd /repo",
            "ls;# x; cd /repo",
            "ls && # x; cd /repo",
            "# x; cd /repo",
        ] {
            let input = serde_json::json!({ "command": command }).to_string();
            assert!(named("Bash", &input).is_empty(), "{command:?}");
        }
        // A comment ends at its line.
        assert_eq!(
            named("Bash", r#"{"command": "ls # note\ncd /repo"}"#),
            ["/repo"]
        );
        // A `#` inside a word is no comment.
        assert_eq!(
            named("Bash", r#"{"command": "echo a#b; cd /repo"}"#),
            ["/repo"]
        );
    }

    #[test]
    fn paths_are_cleaned_lexically() {
        assert_eq!(
            named("Bash", r#"{"command": "cd //repo/./src/ && ls"}"#),
            ["/repo/src"]
        );
        assert_eq!(
            named("Read", r#"{"file_path": "/repo//src/./x.rs"}"#),
            ["/repo/src"]
        );
    }

    #[test]
    fn at_most_the_cap_each_once() {
        let command: Vec<String> = (0..TOOL_FOLDERS + 3)
            .map(|index| format!("cd /r{index}"))
            .collect();
        let input = serde_json::json!({ "command": command.join("; ") }).to_string();
        let named = named("Bash", &input);
        assert_eq!(named.len(), TOOL_FOLDERS);
        assert_eq!(named[0], "/r0");
    }

    #[test]
    fn other_tools_and_no_input_name_no_folder() {
        assert!(named("WebFetch", r#"{"url": "file:///repo/x"}"#).is_empty());
        assert!(named("mcp__fs__read", r#"{"file_path": "/repo/x"}"#).is_empty());
        assert!(named("LS", r#"{"path": "/repo"}"#).is_empty());
        assert!(folders("Read", None).is_empty());
    }

    #[test]
    fn a_path_with_more_lines_names_no_folder() {
        assert!(named("Read", r#"{"file_path": "/repo/x\n/other/y"}"#).is_empty());
    }
}
