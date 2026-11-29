#!/usr/bin/env python3
"""INS-P1: print the sanitized shape of a JSON config file.

Usage: config-shape.py FILE [--depth N] [--skeleton OUT [--max-entries N]] [--sanitize OUT]

Prints formatting traits (indent, separators, trailing newline, line endings, escapes) and the key
tree with value types, never values. Keys under maps whose keys are user data (project paths, MCP
server names, plugin and marketplace names, anything that looks like a path, URL or email) are replaced
with placeholders. With --skeleton, also writes a sanitized JSON file with the same nesting, key
order and placeholder values, re-serialized with the file's indent (exact for files already in
`JSON.stringify(_, null, 2)` form); --max-entries trims maps of user data to N entries. With --sanitize,
writes a copy that keeps every byte outside string and number tokens (whitespace, layout, key order)
and replaces values and private keys with placeholders of the same kind.

Takes the path as an argument and reads nothing else; there is no default file.
"""

import ast
import json
import re
import sys

# Maps whose keys are user data, by key name (at any depth).
DYNAMIC_MAPS = {
    "projects",
    "mcpServers",
    "env",
    "enabledPlugins",
    "extraKnownMarketplaces",
    "githubRepoPaths",
    "cachedStatsigGates",
    "cachedGrowthBookFeatures",
    "cachedDynamicConfigs",
    "s1mAccessCache",
    "skillUsage",
    "toolUsage",
    "tipsHistory",
    "passesEligibilityCache",
    "groveConfigCache",
    "additionalModelOptionsCache",
    "clientDataCache",
    "overageCreditGrantCache",
    "subscriptionNoticeCount",
    "feedbackSurveyState",
    "lastModelUsage",
    "lastAPIDuration",
    "exampleFiles",
    "reactVulnerabilityCache",
}
PRIVATE_KEY = re.compile(r"[/\\@:]|^\.|^~|https?|\s")


def traits(raw: bytes) -> dict:
    text = raw.decode("utf-8")
    lines = text.split("\n")
    indent = None
    for line in lines[1:]:
        stripped = line.lstrip(" \t")
        if stripped and len(stripped) != len(line):
            indent = repr(line[: len(line) - len(stripped)])
            break
    return {
        "bytes": len(raw),
        "lines": len(lines),
        "bom": raw.startswith(b"\xef\xbb\xbf"),
        "crlf": b"\r\n" in raw,
        "trailing_newline": raw.endswith(b"\n"),
        "first_indent": indent,
        "tabs_for_indent": any(l.startswith("\t") for l in lines),
        "colon_space": '": ' in text,
        "colon_no_space": bool(re.search(r'":[^ \n]', text)),
        "empty_object_inline": "{}" in text,
        "empty_array_inline": "[]" in text,
        "multiline_empty_object": bool(re.search(r"\{\n\s*\}", text)),
        "unicode_escapes": "\\u" in text,
        "raw_non_ascii": any(b > 0x7F for b in raw),
        "escaped_slash": "\\/" in text,
        "comments": bool(re.search(r'^\s*//|/\*', text, re.M)),
        "trailing_commas": bool(re.search(r",\s*[}\]]", text)),
        "single_line": len(lines) <= 2,
    }


def type_name(v) -> str:
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "bool"
    if isinstance(v, (int, float)):
        return "number"
    if isinstance(v, str):
        return "string"
    if isinstance(v, list):
        return f"array[{len(v)}]"
    return f"object{{{len(v)}}}"


def safe_key(key: str, parent: str, index: int) -> str:
    if parent in DYNAMIC_MAPS or PRIVATE_KEY.search(key):
        return f"<{parent or 'key'}-{index}>"
    return key


def walk(v, path, depth, max_depth, parent=""):
    if isinstance(v, dict):
        for i, (k, child) in enumerate(v.items()):
            sk = safe_key(k, parent, i)
            print(f"{'  ' * depth}{sk}: {type_name(child)}")
            if depth + 1 < max_depth:
                walk(child, path + [sk], depth + 1, max_depth, k)
    elif isinstance(v, list) and v:
        # Arrays: show the first element's shape and how many share it.
        print(f"{'  ' * depth}[0]: {type_name(v[0])}")
        if depth + 1 < max_depth:
            walk(v[0], path + ["[0]"], depth + 1, max_depth, parent)


KEEP_VALUES = {"type"}  # Values that are enumerations, not user data.
NON_ASCII_PLACEHOLDER = "<string \u2026>"  # Keeps the "raw non-ASCII" trait.


def skeleton(v, context="top", max_entries=None, key="", non_ascii=False):
    """Placeholder copy. Key names are kept only where they are Claude Code's own field names: the
    top level, a project entry and an MCP server entry. Everything else is a numbered placeholder."""
    if isinstance(v, dict):
        items = list(v.items())
        if max_entries is not None and context not in ("top", "project", "server"):
            items = items[:max_entries]
        out = {}
        for i, (k, c) in enumerate(items):
            if context == "top":
                name, child = k, {"projects": "projects", "mcpServers": "servers"}.get(k, "other")
            elif context == "projects":
                name, child = f"<project-{i}>", "project"
            elif context == "project":
                name, child = k, "servers" if k == "mcpServers" else "other"
            elif context == "servers":
                name, child = f"<server-{i}>", "server"
            elif context == "server":
                name, child = k, "other"
            else:
                name, child = f"<key-{i}>", "other"
            out[name] = skeleton(c, child, max_entries, k, non_ascii)
        return out
    if isinstance(v, list):
        items = v[:max_entries] if max_entries is not None else v
        return [skeleton(c, "other", max_entries, key, non_ascii) for c in items]
    if isinstance(v, str) and key in KEEP_VALUES and context == "other" and len(v) < 16:
        return v
    if isinstance(v, str) and non_ascii and any(ord(ch) > 127 for ch in v):
        return NON_ASCII_PLACEHOLDER
    if isinstance(v, bool) or v is None:
        return v
    if isinstance(v, (int, float)):
        return 0
    return "<string>"


def sanitize(text: str) -> str:
    """Token-level rewrite: strings and numbers become placeholders; all other bytes are kept."""
    out = []
    i = 0
    n = len(text)
    stack = []  # entries: [kind, parent_key, member_index, expecting_key, last_key]
    while i < n:
        c = text[i]
        if c in "{[":
            parent = stack[-1][4] if stack else ""
            stack.append([c, parent, -1, c == "{", ""])
            out.append(c)
            i += 1
        elif c in "}]":
            stack.pop()
            out.append(c)
            i += 1
        elif c == ",":
            if stack and stack[-1][0] == "{":
                stack[-1][3] = True
            out.append(c)
            i += 1
        elif c == '"':
            j = i + 1
            while text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            raw = text[i : j + 1]
            value = json.loads(raw)
            top = stack[-1] if stack else None
            if top and top[0] == "{" and top[3]:
                top[2] += 1
                top[3] = False
                top[4] = value
                out.append(json.dumps(safe_key(value, top[1], top[2]), ensure_ascii=False))
            else:
                key = top[4] if top and top[0] == "{" else ""
                out.append(raw if key in KEEP_VALUES else '"<string>"')
            i = j + 1
        elif c in "-0123456789":
            j = i
            while j < n and text[j] in "+-.eE0123456789":
                j += 1
            out.append("0")
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def main() -> int:
    args = sys.argv[1:]
    if not args or args[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 2
    path = args[0]
    max_depth = int(args[args.index("--depth") + 1]) if "--depth" in args else 3
    raw = open(path, "rb").read()
    print("traits:", json.dumps(traits(raw), indent=1))
    data = json.loads(raw, object_pairs_hook=dict)
    print("tree:")
    walk(data, [], 1, max_depth)
    if "--skeleton" in args:
        out = args[args.index("--skeleton") + 1]
        t = traits(raw)
        indent = 2 if t["first_indent"] == repr("  ") else (ast.literal_eval(t["first_indent"]) if t["first_indent"] else None)
        max_entries = int(args[args.index("--max-entries") + 1]) if "--max-entries" in args else None
        text = json.dumps(skeleton(data, max_entries=max_entries, non_ascii=t["raw_non_ascii"]), indent=indent, ensure_ascii=not t["raw_non_ascii"])
        if t["trailing_newline"]:
            text += "\n"
        open(out, "w").write(text)
    if "--sanitize" in args:
        out = args[args.index("--sanitize") + 1]
        open(out, "w").write(sanitize(raw.decode("utf-8")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
