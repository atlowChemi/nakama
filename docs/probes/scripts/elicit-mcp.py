#!/usr/bin/env python3
"""HKH-P1b (#189): a tiny MCP server whose one tool asks the user for input (an MCP elicitation).

Usage, from a throwaway project's `.mcp.json` (never the real `~/.claude.json`):

    {"mcpServers": {"probe-elicit": {"command": "/absolute/path/to/python3",
                                     "args": ["-I", "/absolute/path/to/elicit-mcp.py"]}}}

The tool `ask_color` sends `elicitation/create` to the client with a one-field form (a color: red,
green or blue) and returns what came back: `accept` with the answer, `decline` or `cancel`. That is
all it does, so Claude Code's `Elicitation` and `ElicitationResult` hooks fire for it. It reads
nothing and writes nothing but stdio: JSON-RPC 2.0, one message per line (the MCP stdio
transport), protocol version 2025-06-18 (the first with elicitation). Standard library only.

While a form is open it stops waiting when the client cancels the call
(`notifications/cancelled`) or after WAIT_SECONDS without an answer, so it never stays stuck.
"""

import json
import os
import queue
import sys
import threading

SERVER = {"name": "probe-elicit", "version": "0.2.0"}
# The protocol versions this server implements. A client asking for another gets the newest of
# these, and decides itself whether it can use it.
PROTOCOL_VERSIONS = ("2025-06-18",)
# How long an open form is waited for. PROBE_ELICIT_WAIT_SECONDS overrides it (the script's tests).
WAIT_SECONDS = float(os.environ.get("PROBE_ELICIT_WAIT_SECONDS", "120"))
TOOL = {
    "name": "ask_color",
    "description": "Ask the user to pick a color (red, green or blue) in a form. Takes no input.",
    "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False},
}
FORM = {
    "message": "Pick a color for the probe.",
    "requestedSchema": {
        "type": "object",
        "properties": {
            "color": {
                "type": "string",
                "title": "Color",
                "enum": ["red", "green", "blue"],
            }
        },
        "required": ["color"],
    },
}
EOF_MARK = object()


def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def reply(request_id, result=None, error=None):
    message = {"jsonrpc": "2.0", "id": request_id}
    if error is None:
        message["result"] = result if result is not None else {}
    else:
        message["error"] = error
    send(message)


def tool_text(request_id, text, is_error=False):
    result = {"content": [{"type": "text", "text": text}]}
    if is_error:
        result["isError"] = True
    reply(request_id, result)


def read_stdin(inbox):
    """Puts every JSON object read from stdin into `inbox`, then EOF_MARK. Anything that is not a
    JSON object (a parse error, a batch array, a bare value) is skipped."""
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if isinstance(message, dict):
            inbox.put(message)
    inbox.put(EOF_MARK)


def wait_for_answer(inbox, call_id, elicit_id):
    """The client's answer to `elicit_id`, or None when the call was cancelled, the wait ran out
    or stdin closed (then `closed` is True)."""
    while True:
        try:
            other = inbox.get(timeout=WAIT_SECONDS)
        except queue.Empty:
            return None, False
        if other is EOF_MARK:
            return None, True
        if other.get("id") == elicit_id and "method" not in other:
            return other, False
        method = other.get("method")
        if method == "notifications/cancelled":
            cancelled = (other.get("params") or {}).get("requestId")
            if cancelled in (call_id, elicit_id):
                return None, False
        elif method == "ping" and "id" in other:
            reply(other["id"])
        elif method is not None and "id" in other:
            reply(other["id"], error={"code": -32603, "message": "Busy: a form is open"})


def call_tool(inbox, message, state):
    request_id = message.get("id")
    if (message.get("params") or {}).get("name") != TOOL["name"]:
        reply(request_id, error={"code": -32602, "message": "Unknown tool"})
        return True
    if not state["can_elicit"]:
        tool_text(request_id, "The client does not support elicitation.", is_error=True)
        return True
    state["next_id"] += 1
    elicit_id = f"elicit-{state['next_id']}"
    send({"jsonrpc": "2.0", "id": elicit_id, "method": "elicitation/create", "params": FORM})
    answer, closed = wait_for_answer(inbox, request_id, elicit_id)
    if closed:
        return False
    if answer is None:
        # Cancelled, or no answer in time. A cancelled request needs no reply, but one is harmless
        # and ends the call for a client that did not mean to cancel it.
        tool_text(request_id, f"No answer to the form (cancelled, or none within {WAIT_SECONDS:g} s).", is_error=True)
    elif "error" in answer:
        tool_text(request_id, "elicitation failed: " + json.dumps(answer["error"]), is_error=True)
    else:
        result = answer.get("result") or {}
        tool_text(request_id, "action: " + str(result.get("action")) + ", content: " + json.dumps(result.get("content")))
    return True


def main():
    inbox = queue.Queue()
    threading.Thread(target=read_stdin, args=(inbox,), daemon=True).start()
    state = {"next_id": 0, "can_elicit": False}
    while True:
        message = inbox.get()
        if message is EOF_MARK:
            return
        method = message.get("method")
        request_id = message.get("id")
        if method == "initialize":
            params = message.get("params") or {}
            state["can_elicit"] = "elicitation" in (params.get("capabilities") or {})
            asked = params.get("protocolVersion")
            version = asked if asked in PROTOCOL_VERSIONS else PROTOCOL_VERSIONS[0]
            reply(
                request_id,
                {"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": SERVER},
            )
        elif method == "tools/list":
            reply(request_id, {"tools": [TOOL]})
        elif method == "tools/call":
            if not call_tool(inbox, message, state):
                return
        elif method == "ping":
            reply(request_id)
        elif request_id is not None and method is not None:
            reply(request_id, error={"code": -32601, "message": "Method not found"})
        # Notifications (no id) and stray responses need no answer.


if __name__ == "__main__":
    main()
