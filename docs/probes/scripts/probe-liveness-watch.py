#!/usr/bin/env python3
"""ING-P1 (#15): watch the processes that run hooks, and log when they exit (kqueue NOTE_EXIT).

Usage: probe-liveness-watch.py CAPTURE_DIR

probe-capture.sh starts it in the background. It polls CAPTURE_DIR for capture records written
after it started, registers an EVFILT_PROC / NOTE_EXIT filter on each new process in a record's
process chain (the agent, and its ancestors such as Desktop's `disclaimer` wrapper) and on the
agent's CLAUDE_PID, and appends one JSON line per registration and per exit to
CAPTURE_DIR/liveness.jsonl (mode 0600). That is the signal ING-5's liveness tracking would use, so
the log shows whether it fires for each way a session ends.

Each exit line says only which PID exited and when. The exit status is NOT available: macOS fills
NOTE_EXIT's status only for the watcher's own children, so for these processes it always reads 0,
whatever the real status or signal. The log records PIDs, times and executable names, never
payload content.
"""

import json
import os
import select
import signal
import sys
import time

STARTUP_SLACK_US = 5_000_000


def now_us():
    return time.time_ns() // 1000


def main():
    if len(sys.argv) != 2:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    capture_dir = sys.argv[1]
    log_path = os.path.join(capture_dir, "liveness.jsonl")
    fd = os.open(log_path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    log = os.fdopen(fd, "a", buffering=1)

    def write(record):
        record["at_us"] = now_us()
        log.write(json.dumps(record) + "\n")

    started_us = now_us()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    write({"event": "watcher_started", "watcher_pid": os.getpid()})

    kq = select.kqueue()
    seen_files = {}  # name -> whether the record was complete when read
    watched = {}  # pid -> exe basename

    def watch(pid, depth, exe, name):
        if not isinstance(pid, int) or pid <= 1 or pid in watched:
            return
        watched[pid] = exe
        event = select.kevent(
            pid,
            filter=select.KQ_FILTER_PROC,
            flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
            fflags=select.KQ_NOTE_EXIT,
        )
        entry = {"pid": pid, "depth": depth, "exe": exe, "capture": name}
        try:
            kq.control([event], 0, 0)
            write({"event": "watch", **entry})
        except ProcessLookupError:
            write({"event": "already_gone", **entry})

    while True:
        try:
            names = sorted(os.listdir(capture_dir))
        except FileNotFoundError:
            write({"event": "watcher_stopped", "reason": "capture folder removed"})
            return 0
        for name in names:
            # A first record (complete: false) is read again once the full one replaces it.
            if not name.endswith(".json") or name.startswith(".") or seen_files.get(name):
                continue
            try:
                with open(os.path.join(capture_dir, name), encoding="utf-8") as f:
                    record = json.load(f)
            except (OSError, ValueError):
                continue
            seen_files[name] = bool(record.get("complete"))
            # probe-capture.sh's own test run.
            if record.get("hook") == "NakamaProbeSelfTest":
                continue
            # Older records name processes that may be gone and their PIDs reused. A few seconds
            # of slack keep a hook that ran while the watcher was starting.
            if record.get("started_at_us", 0) < started_us - STARTUP_SLACK_US:
                continue
            # The chain first, so the agent keeps its name and depth when it is also CLAUDE_PID.
            for depth, process in enumerate(record.get("ancestors") or [{"pid": record.get("ppid")}]):
                watch(process.get("pid"), depth, os.path.basename(process.get("exe") or ""), name)
            agent = (record.get("env_values") or {}).get("CLAUDE_PID", "")
            if agent.isdigit():
                watch(int(agent), "CLAUDE_PID", "", name)
        for event in kq.control(None, 64, 0.25):
            if event.filter == select.KQ_FILTER_PROC and event.fflags & select.KQ_NOTE_EXIT:
                # No exit status: see the module docs.
                write({"event": "exit", "pid": event.ident, "exe": watched.get(event.ident, "")})

if __name__ == "__main__":
    sys.exit(main())
