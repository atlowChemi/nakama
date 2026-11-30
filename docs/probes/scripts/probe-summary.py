#!/usr/bin/env python3
"""HKH-P1 (#21), HKH-P2 (#22), ING-P1 (#15): summarise a probe capture folder.

Usage: probe-summary.py CAPTURE_DIR [--timeline] [--values FIELD[,FIELD...]]

Reads the capture files the debug helper wrote (see probe-capture.sh) and prints:

- captures per session and hook (sessions as S1, S2, ... in order of first capture), and how many
  records are incomplete (`complete: false`: the helper was cut short after reading stdin) or have
  no payload (stdin never closed, or the run ended while writing it). A helper killed before it
  read stdin leaves no record at all, so a missing record does not prove a hook did not fire;
- helper timings per hook: stdin read and whole run, median and maximum;
- which payload fields appear in which hooks (top-level keys, and the keys one level inside
  objects, as `tool_input.command`), with how many captures of the hook had each;
- distinct values of a few low-risk enum-like fields (below), and the CLAUDE* variable names
  with how many captures had each, and the values of CLAUDE_CODE_ENTRYPOINT;
- the Claude Code versions (from CLAUDE_CODE_EXECPATH) and the process chain shapes (executable
  names only);
- with --timeline, each session's hooks in order with relative times;
- process exits from liveness.jsonl, if the liveness watcher ran.

It never prints prompts, tool input or output, messages, paths, titles or other free text. Payload
values are printed only for the fields in ENUM_FIELDS (plus any named with --values, at your own
risk). Check the output before sharing it: `tool_name` and `mcp_server_name` show the names of the
MCP tools and connectors used. Session ids are replaced with S1, S2, ...
"""

import json
import os
import re
import statistics
import sys
from collections import Counter, defaultdict

ENUM_FIELDS = [
    "hook_event_name",
    "source",
    "reason",
    "notification_type",
    "permission_mode",
    "tool_name",
    "agent_type",
    "trigger",
    "stop_hook_active",
    "mcp_server_name",
    "action",
    "mode",
]

# A version as a whole path segment: `.../claude-code/2.1.331/...` or `.../versions/2.1.322`.
VERSION = re.compile(r"(?:^|/)(\d+\.\d+\.\d+)(?:/|$)")


def load(capture_dir):
    captures = []
    for name in sorted(os.listdir(capture_dir)):
        if not name.endswith(".json") or name.startswith("."):
            continue
        try:
            with open(os.path.join(capture_dir, name), encoding="utf-8") as f:
                record = json.load(f)
        except (OSError, ValueError) as error:
            print(f"skipped {name}: {type(error).__name__}", file=sys.stderr)
            continue
        payload = None
        if record.get("stdin_file"):
            try:
                with open(os.path.join(capture_dir, record["stdin_file"]), "rb") as f:
                    payload = json.loads(f.read())
            except (OSError, ValueError):
                payload = None
        record["payload"] = payload if isinstance(payload, dict) else None
        captures.append(record)
    captures.sort(key=lambda r: r.get("started_at_us", 0))
    return captures


def ms(us):
    return f"{us / 1000:.1f}"


def field_paths(payload):
    paths = []
    for key, value in payload.items():
        paths.append(key)
        if isinstance(value, dict):
            paths.extend(f"{key}.{inner}" for inner in value)
    return paths


def short_value(value):
    text = json.dumps(value) if not isinstance(value, str) else value
    return text if len(text) <= 60 else text[:57] + "..."


def version(path):
    match = VERSION.search(path or "")
    return match.group(1) if match else None


def chain_shape(record):
    parts = []
    for process in record.get("ancestors") or []:
        exe = process.get("exe") or "?"
        name = os.path.basename(exe)
        found = version(exe)
        parts.append(f"{name}@{found}" if found else name)
    return " <- ".join(parts) or "(none)"


def main():
    args = sys.argv[1:]
    if not args or args[0].startswith("-"):
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    capture_dir, timeline, extra = args[0], False, []
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == "--timeline":
            timeline = True
        elif flag == "--values" and rest:
            extra = rest.pop(0).split(",")
        else:
            print(f"unknown argument {flag}", file=sys.stderr)
            return 2
    captures = load(capture_dir)
    incomplete = sum(1 for r in captures if not r.get("complete"))
    no_payload = sum(1 for r in captures if r["payload"] is None)
    print(f"{len(captures)} captures in {capture_dir}, {incomplete} incomplete, "
          f"{no_payload} without a readable payload")
    if not captures:
        return 0

    sessions = {}
    def alias(record):
        sid = (record["payload"] or {}).get("session_id")
        if not isinstance(sid, str):
            return "(no session_id)"
        return sessions.setdefault(sid, f"S{len(sessions) + 1}")

    for record in captures:
        record["alias"] = alias(record)

    hooks = sorted({r.get("hook", "?") for r in captures})
    print("\n## Captures per session and hook\n")
    per = defaultdict(Counter)
    entry = {}
    for record in captures:
        per[record["alias"]][record.get("hook", "?")] += 1
        entry.setdefault(record["alias"], (record.get("env_values") or {}).get("CLAUDE_CODE_ENTRYPOINT", "-"))
    for session, counts in per.items():
        listed = ", ".join(f"{hook} {counts[hook]}" for hook in hooks if counts[hook])
        print(f"- {session} (entrypoint {entry[session]}): {listed}")

    print("\n## Helper timings per hook (ms: stdin read median/max, whole run median/max)\n")
    for hook in hooks:
        rows = [r for r in captures if r.get("hook") == hook]
        reads = [r["stdin_read_at_us"] - r["started_at_us"] for r in rows if r.get("stdin_read_at_us")]
        runs = [r["finished_at_us"] - r["started_at_us"] for r in rows if r.get("finished_at_us")]
        no_stdin = sum(1 for r in rows if r.get("stdin_file") is None)
        line = f"- {hook} ({len(rows)}):"
        if reads:
            line += f" stdin {ms(statistics.median(reads))}/{ms(max(reads))}"
        if runs:
            line += f", run {ms(statistics.median(runs))}/{ms(max(runs))}"
        if no_stdin:
            line += f", {no_stdin} without stdin"
        print(line)

    print("\n## Payload fields per hook (captures with the field / captures of the hook)\n")
    for hook in hooks:
        rows = [r for r in captures if r.get("hook") == hook]
        counts = Counter(p for r in rows if r["payload"] for p in field_paths(r["payload"]))
        bad = sum(1 for r in rows if r["payload"] is None)
        print(f"- {hook} ({len(rows)}{f', {bad} not a JSON object' if bad else ''}):")
        for path in sorted(counts):
            print(f"    {path} {counts[path]}/{len(rows)}")

    print("\n## Values of enum-like fields per hook\n")
    for hook in hooks:
        rows = [r for r in captures if r.get("hook") == hook and r["payload"]]
        lines = []
        for field in ENUM_FIELDS + extra:
            values = Counter(short_value(r["payload"][field]) for r in rows if field in r["payload"])
            if values:
                lines.append(f"    {field}: " + ", ".join(f"{v} ({n})" for v, n in values.most_common()))
        if lines:
            print(f"- {hook}:")
            print("\n".join(lines))

    print("\n## CLAUDE* environment variable names (captures with it / all captures)\n")
    names = Counter(n for r in captures for n in r.get("env_names") or [])
    for name in sorted(names):
        print(f"- {name} {names[name]}/{len(captures)}")
    entrypoints = Counter((r.get("env_values") or {}).get("CLAUDE_CODE_ENTRYPOINT", "(unset)") for r in captures)
    print("\nCLAUDE_CODE_ENTRYPOINT values: " + ", ".join(f"{v} ({n})" for v, n in entrypoints.most_common()))

    print("\n## Claude Code versions (from CLAUDE_CODE_EXECPATH)\n")
    versions = Counter(
        (
            (r.get("env_values") or {}).get("CLAUDE_CODE_ENTRYPOINT", "(unset)"),
            version((r.get("env_values") or {}).get("CLAUDE_CODE_EXECPATH")) or "(unknown)",
        )
        for r in captures
    )
    for (entrypoint, found), n in versions.most_common():
        print(f"- {entrypoint}: {found} ({n})")

    print("\n## Process chains (helper's parent first)\n")
    for shape, n in Counter(chain_shape(r) for r in captures).most_common():
        print(f"- {shape} ({n})")

    if timeline:
        print("\n## Timeline per session (ms since the session's first capture)\n")
        for session in per:
            rows = [r for r in captures if r["alias"] == session]
            first = rows[0]["started_at_us"]
            print(f"- {session}:")
            for r in rows:
                payload = r["payload"] or {}
                details = [f"{f}={short_value(payload[f])}" for f in ENUM_FIELDS + extra
                           if f in payload and f != "hook_event_name"]
                print(f"    +{ms(r['started_at_us'] - first):>10} {r.get('hook', '?'):<20} "
                      f"ppid {r.get('ppid')} {' '.join(details)}")

    liveness = os.path.join(capture_dir, "liveness.jsonl")
    if os.path.exists(liveness):
        print("\n## Liveness watcher (kqueue NOTE_EXIT; exit times only, no exit status)\n")
        with open(liveness, encoding="utf-8") as f:
            for line in f:
                try:
                    event = json.loads(line)
                except ValueError:
                    continue
                kind = event.get("event")
                if kind in ("watch", "already_gone"):
                    print(f"- {kind}: pid {event.get('pid')} ({event.get('exe')}, depth {event.get('depth')})")
                elif kind == "exit":
                    # Exited at that time; the exit status is not available (see the watcher).
                    print(f"- exit: pid {event.get('pid')} ({event.get('exe')}) at_us {event.get('at_us')}")
                else:
                    print(f"- {kind}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
