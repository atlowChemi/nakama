/**
 * Markdown fixtures for tests and stories (ADR 0003): what agents write, and hostile input that
 * must render as text with no script, image, frame, `on*` attribute or disallowed link.
 */

/** Agent-style markdown: headings, lists, a task list, code, a table, a quote and links. */
export const AGENT_REPLY = `## Done

I ran the tests and fixed the parser:

1. **Read** \`src/parse.rs\` and found the bug.
2. Changed \`push_line\` to skip blank lines.
   - kept the old behaviour for \`\\r\\n\`
3. Re-ran \`cargo test\`.

- [x] Tests pass
- [ ] Docs updated

\`\`\`rust
fn push_line(&mut self, line: &[u8]) -> bool {
    // Empty lines are ignored.
    if line.is_empty() {
        return true;
    }
    self.read_line(line)
}
\`\`\`

| Check | Result |
| :---- | -----: |
| fmt   | ok     |
| tests | 601    |

> Note: the CI run is still queued.

See https://example.com/docs and [the spec](https://example.com/spec), or mail ops@example.com.`;

/** Raw HTML and script: shown as their own characters. */
export const HOSTILE_HTML = `<script>alert(1)</script>

<img src=x onerror="alert(1)">

<a href="javascript:alert(1)">click</a>

<iframe src="https://example.com"></iframe>

Inline <b onmouseover="alert(1)">bold</b> text.`;

/** Links that must not become links: dangerous, encoded, mixed-case, relative. */
export const HOSTILE_LINKS = `- [js](javascript:alert(1))
- [encoded](jav&#x61;script:alert(1))
- [mixed](JaVaScRiPt:alert(1))
- <javascript:alert(1)>
- [vb](vbscript:msgbox(1))
- [data](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)
- [file](file:///etc/passwd)
- [relative](/settings)
- [protocol-relative](//evil.example.com/x)
- [safe](https://example.com/ok)`;

/** A remote image (a tracking pixel): never loaded. */
export const REMOTE_IMAGE = `![tracking pixel](https://example.com/pixel.png)

![data image](data:image/png;base64,iVBORw0KGgo=)`;
