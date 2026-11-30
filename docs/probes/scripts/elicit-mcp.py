#!/usr/bin/env python3
"""HKH-P1b (#189): a tiny MCP server whose one tool asks the user for input (an MCP elicitation).

Usage, from a throwaway project's `.mcp.json` (never the real `~/.claude.json`):

    {"mcpServers": {"probe-elicit": {"command": "python3", "args": ["-I", "/path/to/elicit-mcp.py"]}}}

The tool `ask_color` sends `elicitation/create` to the client with a one-field form (a color: red,
green or blue) and returns what came back: `accept` with the answer, `decline` or `cancel`. That is
all it does, so Claude Code's `Elicitation` and `ElicitationResult` hooks fire for it. It reads
nothing and writes nothing but stdio: JSON-RPC 2.0, one message per line (the MCP stdio
transport). Standard library only.
"""

import json
import sys

SERVER = {"name": "probe-elicit", "version": "0.1.0"}
FALLBACK_PROTOCOL = "2025-06-18"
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


def messages():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            yield json.loads(line)
        except ValueError:
            send({"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}})


def main():
    incoming = messages()
    next_id = 0
    client_can_elicit = False
    for message in incoming:
        method = message.get("method")
        request_id = message.get("id")
        if method == "initialize":
            params = message.get("params") or {}
            client_can_elicit = "elicitation" in (params.get("capabilities") or {})
            reply(
                request_id,
                {
                    "protocolVersion": params.get("protocolVersion") or FALLBACK_PROTOCOL,
                    "capabilities": {"tools": {}},
                    "serverInfo": SERVER,
                },
            )
        elif method == "tools/list":
            reply(request_id, {"tools": [TOOL]})
        elif method == "tools/call":
            if (message.get("params") or {}).get("name") != TOOL["name"]:
                reply(request_id, error={"code": -32602, "message": "Unknown tool"})
                continue
            if not client_can_elicit:
                reply(request_id, {"content": [{"type": "text", "text": "The client does not support elicitation."}], "isError": True})
                continue
            next_id += 1
            elicit_id = f"elicit-{next_id}"
            send({"jsonrpc": "2.0", "id": elicit_id, "method": "elicitation/create", "params": FORM})
            answer = None
            for other in incoming:
                if other.get("id") == elicit_id and "method" not in other:
                    answer = other
                    break
                # Anything else while waiting: answer pings, refuse other requests.
                if other.get("method") == "ping":
                    reply(other.get("id"))
                elif "id" in other and "method" in other:
                    reply(other["id"], error={"code": -32603, "message": "Busy"})
            if answer is None:
                return
            if "error" in answer:
                text = "elicitation failed: " + json.dumps(answer["error"])
            else:
                result = answer.get("result") or {}
                text = "action: " + str(result.get("action")) + ", content: " + json.dumps(result.get("content"))
            reply(request_id, {"content": [{"type": "text", "text": text}]})
        elif method == "ping":
            reply(request_id)
        elif request_id is not None and method is not None:
            reply(request_id, error={"code": -32601, "message": "Method not found"})
        # Notifications (no id) need no answer.


if __name__ == "__main__":
    main()
